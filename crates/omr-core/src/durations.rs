//! Note values: beams, flags and augmentation dots of the notes that have been found.

use crate::barlines::{Barline, BarlineKind};
use crate::heads::{HeadKind, Known, NoteHead, StemDirection};
use crate::symbols::{CleanStaff, Span, spans};

/// Coverage from which a pixel counts as ink.
const DARK: f32 = 0.5;
/// The same between flags, where blur fills the gaps.
const DARK_FLAG: f32 = 0.65;
/// Thickness of a beam and distance between the centers of two beams, in staff spacings.
const BEAM: f32 = 0.5;
const BEAM_DISTANCE: f32 = 0.75;
const MAX_BEAMS: usize = 4;

/// Sets `value`, `dots` and `beam` of the heads and `dots` of the rests, except for those set by hand.
pub fn detect_durations(staves: &[CleanStaff], known: &mut Known, heads: &mut [NoteHead]) {
    let mut rest_dots = Vec::new();
    for (i, staff) in staves.iter().enumerate() {
        let bars: Vec<&Barline> = known.barlines.iter().filter(|b| b.staff == i).collect();
        let stems = stems(staff, i, heads);
        let mut occupied = occupied(staff, i, heads, known);
        let marks = Marks { staff, bars: &bars };
        let beams = marks.beams(&stems);
        for (k, stem) in stems.iter().enumerate() {
            let (count, doubt) = if beams[k].count > 0 {
                (beams[k].count, beams[k].doubt)
            } else {
                marks.flags(stem)
            };
            // Where a flag meets the stem, it can look like a dot.
            let s = staff.spacing;
            let end = stem.head - stem.sign * 0.9 * s;
            let right = stem.x + if beams[k].count == 0 && count > 0 { 1.2 } else { 0.2 } * s;
            occupied.push([stem.x - 0.2 * s, stem.tip.min(end), right, stem.tip.max(end)]);
            occupied.push([
                stem.x - 0.25 * s,
                stem.tip.min(stem.head),
                stem.x + 0.25 * s,
                stem.tip.max(stem.head),
            ]);
            for &h in stem.heads.iter().filter(|&&h| !heads[h].manual).collect::<Vec<_>>() {
                let filled = heads[h].kind[0].value == HeadKind::Filled;
                heads[h].value = if filled { 4 << count } else { 2 };
                heads[h].beam = beams[k].next;
                heads[h].alternative = doubt.filter(|_| filled).map(|n| 4 << n);
            }
        }
        // A stem that was missed or mistaken leaves a quarter in the middle of a beamed group. In a second voice
        // that is normal, so only the length of the measure can decide.
        for (k, stem) in stems.iter().enumerate().filter(|(k, _)| beams[*k].next) {
            let next = stems[k + 1..]
                .iter()
                .find(|s| s.sign == stem.sign && s.x - stem.x > 0.6 * staff.spacing);
            let Some(next) = next else { continue };
            let within = |h: &&mut NoteHead| {
                let inside = h.view.0 > stem.x && h.view.0 < next.x - 0.3 * staff.spacing;
                h.staff == i && !h.manual && h.value == 4 && h.stem.is_some() && inside
            };
            heads
                .iter_mut()
                .filter(within)
                .for_each(|h| h.alternative = Some(4 << beams[k].count));
        }
        for h in heads.iter_mut().filter(|h| h.staff == i && !h.manual) {
            if h.stem.is_none() {
                h.value = 1;
            }
            let (x, y) = h.view;
            // Dots stand in a space: next to the head, or above or below the line it is on.
            let shifts: &[f32] = if h.step % 2 == 0 { &[-0.5, 0.5] } else { &[0.0] };
            h.dots = marks.dots(&occupied, x + 0.62 * h.size * staff.spacing, y, shifts);
        }
        for (k, r) in known
            .rests
            .iter()
            .enumerate()
            .filter(|(_, r)| r.staff == i && !r.manual)
        {
            let y = staff.step_y(r.step);
            rest_dots.push((k, marks.dots(&occupied, r.view.0 + r.view_half_width, y, &[-0.5, 0.5])));
        }
    }
    for (k, dots) in rest_dots {
        known.rests[k].dots = dots;
    }
}

/// Boxes (x0, y0, x1, y1) of the known symbols in the straightened staff. No dots are searched there.
fn occupied(staff: &CleanStaff, index: usize, heads: &[NoteHead], known: &Known) -> Vec<[f32; 4]> {
    let s = staff.spacing;
    let heads = heads.iter().filter(|h| h.staff == index).map(|h| {
        let (w, d) = (0.75 * h.size * s, (0.5 * h.size + 0.12) * s);
        [h.view.0 - w, h.view.1 - d, h.view.0 + w, h.view.1 + d]
    });
    let signs = known.accidentals.iter().filter(|a| a.staff == index).map(|a| a.view);
    let rests = known.rests.iter().filter(|r| r.staff == index).map(|r| {
        let h = r.half_height * r.view_half_width / r.half_width;
        let (x, y) = r.view;
        [x - r.view_half_width, y - h, x + r.view_half_width, y + h]
    });
    heads.chain(signs).chain(rests).collect()
}

/// Stem with the heads on it, in the straightened staff.
struct Stem {
    x: f32,
    /// Free end.
    tip: f32,
    /// Closest head to the free end.
    head: f32,
    /// Direction from the tip to the heads: 1 = down.
    sign: f32,
    size: f32,
    heads: Vec<usize>,
}

/// Stems of the staff from left to right.
fn stems(staff: &CleanStaff, index: usize, heads: &[NoteHead]) -> Vec<Stem> {
    let mut out: Vec<Stem> = Vec::new();
    for (i, h) in heads.iter().enumerate().filter(|(_, h)| h.staff == index) {
        let (Some(direction), Some((x, tip))) = (h.stem, h.tip) else {
            continue;
        };
        let sign = if direction == StemDirection::Up { 1.0 } else { -1.0 };
        let same = |s: &&mut Stem| s.sign == sign && (s.x - x).abs() < 0.3 * staff.spacing && (s.tip - tip).abs() < 1.0;
        match out.iter_mut().find(same) {
            Some(s) => {
                s.heads.push(i);
                if (h.view.1 - tip).abs() < (s.head - tip).abs() {
                    s.head = h.view.1;
                }
            }
            None => out.push(Stem {
                x,
                tip,
                head: h.view.1,
                sign,
                size: h.size,
                heads: vec![i],
            }),
        }
    }
    out.sort_by(|a, b| a.x.total_cmp(&b.x));
    out
}

#[derive(Clone, Copy, Default)]
struct Beams {
    count: u32,
    /// Number without the short extra beams, which are easy to mistake.
    doubt: Option<u32>,
    /// Is there a beam to the next stem?
    next: bool,
}

struct Marks<'a> {
    staff: &'a CleanStaff,
    bars: &'a [&'a Barline],
}

impl Marks<'_> {
    fn beams(&self, stems: &[Stem]) -> Vec<Beams> {
        const MAX_LENGTH: f32 = 16.0;
        let s = self.staff.spacing;
        let mut out = vec![Beams::default(); stems.len()];
        // Beams on the left and right side of each stem: number and slope.
        let mut sides = vec![[(0u32, 0.0f32); 2]; stems.len()];
        for i in 0..stems.len() {
            let a = &stems[i];
            let next = (i + 1..stems.len()).find(|&j| stems[j].sign == a.sign && stems[j].x - a.x > 0.6 * s);
            let Some(j) = next else { continue };
            let b = &stems[j];
            let crosses = self.bars.iter().any(|m| m.u0 > a.x && m.u1 < b.x);
            if crosses || b.x - a.x > MAX_LENGTH * s {
                continue;
            }
            let (n, ya, yb) = self.levels((a.x, a.tip), (b.x, b.tip), a.sign, a.size);
            if n > 0 {
                let slope = (yb - ya) / (b.x - a.x);
                sides[i][1] = (n, slope);
                sides[j][0] = (n, slope);
                out[i].next = true;
            }
        }
        for (i, stem) in stems.iter().enumerate() {
            let [(left, left_slope), (right, right_slope)] = sides[i];
            let mut count = left.max(right);
            // Short extra beams reach only a little to one side.
            while count > 0 && (count as usize) < MAX_BEAMS {
                let hook = |side: f32, slope: f32| {
                    let length = 0.7 * s * stem.size;
                    let (x0, x1) = (stem.x + side * 0.2 * s, stem.x + side * length);
                    let y = stem.tip + stem.sign * self.offset(count as usize, stem.size);
                    (-3..=3).any(|d| {
                        let y = y + d as f32 * 0.06 * s;
                        let at = |x: f32| y + slope * (x - stem.x);
                        self.is_band((x0, at(x0)), (x1, at(x1)), stem.size)
                    })
                };
                let found = (left > 0 && hook(-1.0, left_slope)) || (right > 0 && hook(1.0, right_slope));
                if !found {
                    break;
                }
                count += 1;
            }
            out[i].count = count;
            out[i].doubt = Some(left.max(right)).filter(|&n| n < count);
        }
        out
    }

    /// Distance between the tip of a stem and the center of a beam, 0 = outermost.
    fn offset(&self, level: usize, size: f32) -> f32 {
        (BEAM / 2.0 + level as f32 * BEAM_DISTANCE) * size * self.staff.spacing
    }

    /// Number of beams between two stem tips, and where the first one meets the stems.
    fn levels(&self, a: (f32, f32), b: (f32, f32), sign: f32, size: f32) -> (u32, f32, f32) {
        let s = self.staff.spacing;
        let margin = 0.2 * s;
        // `long`: extra tolerance for stems that seem to go on beyond the beam, for instance into a slur.
        let find = |ya: f32, yb: f32, reach: i32, long: i32| {
            let mut best: Option<(i32, f32, f32)> = None;
            let (from, to) = if sign > 0.0 {
                (-reach, reach + long)
            } else {
                (-reach - long, reach)
            };
            for (da, db) in (from..=to).flat_map(|da| (from..=to).map(move |db| (da, db))) {
                let (ya, yb) = (ya + da as f32 * 0.08 * s, yb + db as f32 * 0.08 * s);
                let slope = (yb - ya) / (b.0 - a.0);
                let from = (a.0 + margin, ya + margin * slope);
                let to = (b.0 - margin, yb - margin * slope);
                let cost = da.abs() + db.abs();
                if best.is_none_or(|b| cost < b.0) && self.is_band(from, to, size) {
                    best = Some((cost, ya, yb));
                }
            }
            best.map(|b| (b.1, b.2))
        };
        let first = self.offset(0, size) * sign;
        let near = |long: i32| find(a.1 + first, b.1 + first, 5, long);
        let Some((ya, yb)) = near(0).or_else(|| near(9)) else {
            return (0, 0.0, 0.0);
        };
        let mut n = 1;
        while (n as usize) < MAX_BEAMS {
            let d = n as f32 * BEAM_DISTANCE * size * s * sign;
            if find(ya + d, yb + d, 2, 0).is_none() {
                break;
            }
            n += 1;
        }
        (n, ya, yb)
    }

    /// Is there a dark band as thick as a beam between the two points?
    fn is_band(&self, a: (f32, f32), b: (f32, f32), size: f32) -> bool {
        const MIN_SHARE: f32 = 0.92;
        let cover = &self.staff.cover;
        let half = 0.3 * BEAM * size * self.staff.spacing;
        let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
        let slope = (b.1 - a.1) / (b.0 - a.0).max(1.0);
        let (mut dark, mut n) = (0, 0);
        let max_light = (1.0 - MIN_SHARE) * (b.0.round() - a.0.round() + 1.0);
        for x in a.0.round() as i32..=b.0.round() as i32 {
            let y = a.1 + slope * (x as f32 - a.0);
            n += 1;
            dark += [-half, 0.0, half].iter().all(|d| {
                let y = (y + d).floor();
                let inside = x >= 0 && (x as usize) < cover.width() && y >= 0.0 && (y as usize) < cover.height();
                inside && cover.at(x as usize, y as usize) >= DARK
            }) as i32;
            if (n - dark) as f32 > max_light + 0.001 {
                return false;
            }
        }
        dark as f32 >= MIN_SHARE * n as f32
    }

    /// Number of flags to the right of the free end of a stem, and the number that is possible as well if they are
    /// blurred. They follow each other from the tip on.
    fn flags(&self, stem: &Stem) -> (u32, Option<u32>) {
        let cover = &self.staff.cover;
        let s = self.staff.spacing * stem.size;
        let length = ((stem.head - stem.tip).abs() - 0.7 * s).min(3.0 * s);
        // Ink in the columns next to the stem, from the tip towards the head.
        let runs = |x: usize| {
            let (mut runs, mut run, mut last) = (0, 0.0, 0.0);
            for d in 0..=length.max(0.0) as i32 {
                let y = stem.tip + stem.sign * d as f32;
                let dark = y >= 0.0
                    && (y as usize) < cover.height()
                    && x < cover.width()
                    && cover.at(x, y as usize) >= DARK_FLAG;
                if dark {
                    run += 1.0;
                } else {
                    if run >= 0.3 * s {
                        runs += 1;
                        last = d as f32;
                    }
                    run = 0.0;
                    if d as f32 - last > 1.1 * s {
                        break;
                    }
                }
            }
            runs + (run >= 0.3 * s) as u32
        };
        // Blurred flags merge in some of the columns, so two agreeing columns are enough.
        let mut counts: Vec<u32> = (0..8)
            .map(|i| runs((stem.x + (0.2 + 0.05 * i as f32) * s) as usize))
            .collect();
        counts.sort_unstable_by(|a, b| b.cmp(a));
        let count = if counts[3] == 0 { 0 } else { counts[1] };
        let other = counts.iter().copied().find(|&n| n > 0 && n != count);
        (count, other.filter(|_| count > 0))
    }

    /// Augmentation dots to the right of `edge`, at one of the heights `y + shift` (in staff spacings).
    fn dots(&self, occupied: &[[f32; 4]], edge: f32, y: f32, shifts: &[f32]) -> u32 {
        const REACH: (f32, f32) = (0.25, 1.6);
        let s = self.staff.spacing;
        let inside: Vec<Span> = spans(s as i32, |x, y| x.hypot(y) <= 0.15 * s);
        // White on each of the four sides: a stem is as narrow as a dot, but goes on above and below.
        let ring = |x: f32, y: f32| (0.29 * s..0.4 * s).contains(&x.hypot(y));
        let sides: [Vec<Span>; 4] = [
            spans(s as i32, |x, y| ring(x, y) && x.abs() <= -y),
            spans(s as i32, |x, y| ring(x, y) && x.abs() <= y),
            spans(s as i32, |x, y| ring(x, y) && y.abs() <= -x),
            spans(s as i32, |x, y| ring(x, y) && y.abs() <= x),
        ];
        let taken = |x: f32, y: f32| {
            occupied
                .iter()
                .any(|b| (b[0]..=b[2]).contains(&x) && (b[1]..=b[3]).contains(&y))
        };
        let repeat = |x: f32| {
            self.bars.iter().any(|b| {
                let right = matches!(b.kind, BarlineKind::RepeatStart | BarlineKind::RepeatBoth) && x > b.u0;
                let left = matches!(b.kind, BarlineKind::RepeatEnd | BarlineKind::RepeatBoth) && x < b.u1;
                let on = (b.u0 - 0.3 * s..b.u1 + 0.3 * s).contains(&x);
                on || (left || right) && (x - b.u0).abs().min((x - b.u1).abs()) < 1.2 * s
            })
        };
        let dot = |x: f32, y: f32| {
            let j = (0.12 * s) as i32;
            (-j..=j).any(|dy| {
                let y = y + dy as f32;
                self.staff.cover.mean(x, y, &inside) >= 0.7
                    && sides.iter().all(|p| self.staff.cover.mean(x, y, p) <= 0.35)
            })
        };
        let find = |from: f32, to: f32, y: f32| {
            (from as i32..=to as i32)
                .map(|x| x as f32)
                .find(|&x| dot(x, y) && !repeat(x) && !taken(x, y))
        };
        shifts
            .iter()
            .map(|d| {
                let y = y + d * s;
                match find(edge + REACH.0 * s, edge + REACH.1 * s, y) {
                    None => 0,
                    Some(x) => {
                        let next = |x: f32| find(x + 0.45 * s, x + 0.95 * s, y);
                        let second = next(x);
                        1 + second.is_some() as u32 + second.and_then(next).is_some() as u32
                    }
                }
            })
            .max()
            .unwrap_or(0)
    }
}

//! Key signatures within a line: after a barline, all staves show the signs of the new key, sometimes behind naturals
//! that cancel the old one.

use crate::accidentals::{Accidental, AccidentalKind, best_sign, shapes};
use crate::barlines::{Barline, BarlineKind};
use crate::shapes::Shapes;
use crate::signatures::{Clef, key_letters, key_step, with_signature};
use crate::symbols::CleanStaff;
use crate::systems::System;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyChange {
    /// Index of the system.
    pub system: usize,
    /// Index of the measure within the staves from which the key is valid.
    pub measure: usize,
    /// Number of sharps, negative for flats.
    pub key: i32,
    /// Middle of the signs on the page, on the middle line of the first staff, and half their width.
    pub x: f32,
    pub y: f32,
    pub half_width: f32,
    pub score: f32,
    /// Set by hand, see [`crate::corrections`].
    pub manual: bool,
    /// At the end of a line, the new key only announces that of the next one.
    pub announced: bool,
    pub(crate) signs: Vec<Accidental>,
}

/// Reads the signs after each barline. `clefs`: those at the beginning of the lines, `changes`: the others, `keys`: of
/// each system.
pub(crate) fn detect_key_changes(
    views: &[CleanStaff],
    systems: &[System],
    barlines: &[Barline],
    clefs: &[Clef],
    changes: &[Clef],
    keys: &[i32],
    signs: &[Accidental],
) -> Vec<KeyChange> {
    let shapes = shapes();
    let mut out: Vec<KeyChange> = Vec::new();
    for (index, (system, &first)) in systems.iter().zip(keys).enumerate() {
        let mut key = first;
        let lines = with_signature(system, views);
        let bars: Vec<Vec<&Barline>> = lines
            .iter()
            .map(|&i| barlines.iter().filter(|b| b.staff == i).collect())
            .collect();
        let count = bars.iter().map(Vec::len).min().unwrap_or(0);
        for measure in 1..=count {
            let places = lines.iter().zip(&bars).map(|(&staff, bars)| {
                let bar = bars[measure - 1];
                let before = changes.iter().rfind(|c| c.staff == staff && c.x < bar.x);
                Place {
                    view: &views[staff],
                    clef: before.unwrap_or(&clefs[staff]),
                    bar,
                    staff,
                }
            });
            let places: Vec<Place> = places.collect();
            let last = bars.iter().all(|b| b.len() == measure);
            if let Some((new, own)) = change(&places, signs, &shapes, key, last) {
                let staff = &views[lines[0]].staff;
                let of_first = own.iter().filter(|a| a.staff == lines[0]);
                let left = of_first.clone().map(|a| a.x - a.half_width).fold(f32::MAX, f32::min);
                let right = of_first.map(|a| a.x + a.half_width).fold(f32::MIN, f32::max);
                let x = (left + right) / 2.0;
                key = new;
                out.push(KeyChange {
                    system: index,
                    measure,
                    key,
                    x,
                    y: staff.center_y(x),
                    half_width: (right - left) / 2.0,
                    score: own.iter().map(|a| a.score).sum::<f32>() / own.len() as f32,
                    manual: false,
                    announced: last && places.iter().any(|p| p.ends_with(&own)),
                    signs: own,
                });
            }
        }
    }
    out
}

/// Beginning of a measure in one of the staves.
struct Place<'a> {
    view: &'a CleanStaff,
    /// Valid there.
    clef: &'a Clef,
    bar: &'a Barline,
    staff: usize,
}

/// The new key and its signs, if the staves agree on it.
fn change(
    places: &[Place],
    signs: &[Accidental],
    shapes: &Shapes,
    key: i32,
    last: bool,
) -> Option<(i32, Vec<Accidental>)> {
    let read: Vec<Option<(i32, Vec<Accidental>)>> = places.iter().map(|p| p.read(signs, shapes, key)).collect();
    let votes = |k: i32| read.iter().flatten().filter(|r| r.0 == k).count();
    let mut keys: Vec<i32> = read.iter().flatten().map(|r| r.0).collect();
    keys.sort_by_key(|&k| std::cmp::Reverse((votes(k), k.abs())));
    keys.dedup();
    let usual = *keys.first()?;
    // The last signs are not found in every staff, but where one shows them, the others have to confirm them.
    let longer = |k: &i32| k.signum() == usual.signum() && k.abs() > usual.abs();
    let mut more: Vec<i32> = keys.iter().copied().filter(longer).collect();
    more.sort_by_key(|k| -k.abs());
    let single = places.iter().all(|p| p.bar.kind == BarlineKind::Single);
    more.into_iter().chain([usual]).find_map(|new| {
        let model = read.iter().position(|r| r.as_ref().is_some_and(|r| r.0 == new))?;
        let (from, signs) = (&places[model], &read[model].as_ref()?.1);
        let all = places.iter().zip(&read).map(|(place, read)| match read {
            Some((k, own)) if *k == new => Some(own.clone()),
            _ => place.like(from, signs, shapes),
        });
        let all: Vec<Option<Vec<Accidental>>> = all.collect();
        let agreeing = all.iter().flatten().count();
        let certain =
            !single || last && from.ends_with(signs) || places.len() > 1 && signs.len() > 1 || signs.len() > 2;
        let enough = 5 * agreeing >= 3 * places.len();
        (certain && enough).then(|| (new, all.into_iter().flatten().flatten().collect()))
    })
}

impl Place<'_> {
    /// Signs that follow the barline and each other closely.
    fn chain(&self, signs: &[Accidental]) -> Vec<Accidental> {
        const AFTER_BARLINE: f32 = 2.5;
        const GAP: f32 = 1.3;
        let s = self.view.spacing;
        let own = signs.iter().filter(|a| a.staff == self.staff && a.step.abs() <= 6);
        let mut own: Vec<Accidental> = own.filter(|a| a.view[2] > self.bar.u1).copied().collect();
        own.sort_by(|a, b| a.view[0].total_cmp(&b.view[0]));
        let mut reach = self.bar.u1 + AFTER_BARLINE * s;
        let near = own.iter().take_while(|a| {
            let near = a.view[0] < reach;
            reach = a.view[2] + GAP * s;
            near
        });
        near.copied().collect()
    }

    /// Reads the signs as those of a key.
    fn read(&self, signs: &[Accidental], shapes: &Shapes, key: i32) -> Option<(i32, Vec<Accidental>)> {
        const MIN_NEXT: f32 = 0.3;
        let chain = self.chain(signs);
        let mut old: Vec<i32> = key_letters(key).collect();
        let cancels = |a: &&Accidental| {
            let letter = (self.clef.middle() + a.step).rem_euclid(7);
            let at = old.iter().position(|&l| l == letter);
            a.kind == AccidentalKind::Natural && at.map(|i| old.remove(i)).is_some()
        };
        let naturals = chain.iter().take_while(cancels).count();
        let next = &chain[naturals..];
        let run = |kind: AccidentalKind| {
            let expected = (0..7).map(|n| key_step(self.clef, kind == AccidentalKind::Flat, n));
            let own = next.iter().zip(expected);
            own.take_while(|(a, step)| a.kind == kind && a.step == *step).count()
        };
        let (flats, sharps) = (run(AccidentalKind::Flat), run(AccidentalKind::Sharp));
        let mut new = sharps as i32 - flats as i32;
        let mut own = chain[..naturals + flats + sharps].to_vec();
        // Where they stand close together, the others are only found at their places.
        while let Some(next) = own.last().and_then(|a| self.next_sign(a, new, shapes)) {
            // A weak one needs another one behind it.
            let clear = |a: &Accidental| a.score >= MIN_NEXT;
            let behind = || self.next_sign(&next, new + new.signum(), shapes);
            if !clear(&next) && !behind().is_some_and(|a| clear(&a)) {
                break;
            }
            own.push(next);
            new += new.signum();
        }
        // The signs of the old key are all cancelled, or there are new ones.
        let valid = if new == 0 {
            naturals > 0 && old.is_empty()
        } else {
            new != key
        };
        // A single sign can belong to a note.
        (valid && (own.len() > 1 || !self.is_before_note(&own[0]))).then_some((new, own))
    }

    /// The sign that follows the last one of this key in those with more signs
    fn next_sign(&self, last: &Accidental, key: i32, shapes: &Shapes) -> Option<Accidental> {
        const MIN_WEAK: f32 = 0.2;
        const DISTANCE: std::ops::Range<f32> = 0.7..1.4;
        let n = key.unsigned_abs() as usize;
        let (s, x) = (self.view.spacing, (last.view[0] + last.view[2]) / 2.0);
        let columns = (x + DISTANCE.start * s) as i32..(x + DISTANCE.end * s) as i32;
        let step = (1..7).contains(&n).then(|| key_step(self.clef, key < 0, n))?;
        let hit = best_sign(self.view, shapes, last.kind, step, MIN_WEAK, columns)?;
        Some(Accidental {
            staff: self.staff,
            ..hit
        })
    }

    /// Does nothing more fit between the signs and the end of the line?
    fn ends_with(&self, signs: &[Accidental]) -> bool {
        const AT_END: f32 = 3.0;
        let own = signs.iter().filter(|a| a.staff == self.staff);
        let end = own.map(|a| a.view[2]).fold(f32::MIN, f32::max);
        self.view.cover.width() as f32 - end < AT_END * self.view.spacing
    }

    /// Is there a head right behind the sign?
    fn is_before_note(&self, sign: &Accidental) -> bool {
        /// In square staff spacings
        const MIN_INK: f32 = 0.45;
        let (s, y) = (self.view.spacing, self.view.step_y(sign.step));
        let columns = (sign.view[2] + 0.1 * s) as i32..(sign.view[2] + 1.5 * s) as i32;
        let rows = (y - 0.45 * s) as i32..(y + 0.45 * s) as i32;
        self.view.cover.total(columns, rows) > MIN_INK * s * s
    }

    /// The signs that another staff of the system has here as well, if all of them are found.
    fn like(&self, model: &Place, signs: &[Accidental], shapes: &Shapes) -> Option<Vec<Accidental>> {
        const MIN_ALIKE: f32 = 0.15;
        let zoom = self.view.spacing / model.view.spacing;
        let shift = model.clef.middle() - self.clef.middle();
        let one = |a: &Accidental| {
            // The same letter, near the middle of the staff.
            let same = [-14, -7, 0, 7, 14].map(|octave| a.step + shift + octave);
            let step = match a.kind {
                AccidentalKind::Natural => same.into_iter().min_by_key(|k| (k - a.step).abs())?,
                kind => {
                    let flat = kind == AccidentalKind::Flat;
                    let n = (0..7).find(|&n| key_step(model.clef, flat, n) == a.step)?;
                    key_step(self.clef, flat, n)
                }
            };
            let x = self.bar.u1 + ((a.view[0] + a.view[2]) / 2.0 - model.bar.u1) * zoom;
            let reach = 0.7 * self.view.spacing;
            let columns = (x - reach) as i32..(x + reach) as i32;
            let hit = best_sign(self.view, shapes, a.kind, step, MIN_ALIKE, columns)?;
            Some(Accidental {
                staff: self.staff,
                ..hit
            })
        };
        signs.iter().map(one).collect()
    }
}

/// Takes the signs of the new keys away from the others. The dots of a repeat cannot stand where a sign is.
pub(crate) fn take_signs(
    changes: &[KeyChange],
    signs: &mut Vec<Accidental>,
    barlines: &mut [Barline],
    views: &[CleanStaff],
) -> Vec<Accidental> {
    /// The dots and a space beside them, in staff spacings.
    const DOTS: f32 = 1.2;
    let own: Vec<Accidental> = changes.iter().flat_map(|c| c.signs.iter().copied()).collect();
    signs.retain(|a| !own.iter().any(|o| o.staff == a.staff && o.covers(a)));
    for bar in barlines {
        let reach = bar.u1 + DOTS * views[bar.staff].spacing;
        let beside = own
            .iter()
            .any(|a| a.staff == bar.staff && a.view[0] < reach && a.view[2] > bar.u1);
        bar.kind = match bar.kind {
            BarlineKind::RepeatStart if beside => BarlineKind::Double,
            BarlineKind::RepeatBoth if beside => BarlineKind::RepeatEnd,
            kind => kind,
        };
    }
    own
}

/// Key of a measure, given that at the beginning of its line.
pub(crate) fn key_at(changes: &[KeyChange], first: i32, system: usize, measure: usize) -> i32 {
    let before = changes
        .iter()
        .rfind(|c| c.system == system && c.measure <= measure && !c.announced);
    before.map_or(first, |c| c.key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Drawing, SPACING};
    use crate::glyphs;
    use crate::signatures::detect_clefs;

    /// A staff with a new key behind a barline; its fifth sign is drawn by `last` in this column.
    fn staff(last: &dyn Fn(&mut Drawing, f32)) -> CleanStaff {
        let mut page = Drawing::staff();
        page.symbol((glyphs::CLEF_G.0, &glyphs::CLEF_G.1), 80.0, -2, 1.0);
        page.line((600.0, page.y(4)), (600.0, page.y(-4)), 3.0);
        for (n, step) in [4, 1, 5, 2].into_iter().enumerate() {
            page.sign(AccidentalKind::Sharp, 630.0 + SPACING * n as f32, step, 1.0);
        }
        last(&mut page, 630.0 + 4.0 * SPACING);
        page.views().remove(0)
    }

    /// Keys and numbers of signs, if `known` signs of each staff are found at first
    fn found(views: &[CleanStaff], known: usize) -> Vec<(i32, usize)> {
        let systems = System::from_joints(&vec![crate::corrections::Joint::System; views.len() - 1]);
        let (clefs, bars) = (detect_clefs(views, &systems), crate::barlines::detect_barlines(views));
        // One by one, as all staves are at the same place of their pages
        let own = |i: usize| {
            let signs = crate::accidentals::detect_accidentals(&views[i..=i], &[], false);
            let own = signs.into_iter().filter(|a| a.x > 600.0).take(known);
            own.map(move |a| Accidental { staff: i, ..a })
        };
        let own: Vec<Accidental> = (0..views.len()).flat_map(own).collect();
        let all = detect_key_changes(views, &systems, &bars, &clefs, &[], &[0], &own);
        all.iter().map(|c| (c.key, c.signs.len())).collect()
    }

    #[test]
    fn signs_of_a_new_key_that_are_not_found_at_first() {
        let view = staff(&|page, x| page.sign(AccidentalKind::Sharp, x, -1, 1.0));
        for known in [1, 3, 5] {
            assert_eq!(found(std::slice::from_ref(&view), known), [(5, 5)]);
        }
    }

    #[test]
    fn one_staff_shows_the_last_sign_better_than_the_others() {
        let clear = staff(&|page, x| page.sign(AccidentalKind::Sharp, x, -1, 1.0));
        // A stroke through the sign
        let worn = staff(&|page, x| {
            page.sign(AccidentalKind::Sharp, x, -1, 1.0);
            page.line((x - 4.0, page.y(-1) - 25.0), (x - 4.0, page.y(-1) + 25.0), 9.0);
        });
        assert_eq!(found(std::slice::from_ref(&worn), 4), [(4, 4)]);
        assert_eq!(found(&[clear, worn.clone(), worn], 4), [(5, 15)]);
    }
}

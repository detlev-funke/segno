//! Whole notes with gaps in their rim, in measures where nothing else would be. There even a torn ring with thick sides is
//! certain, while elsewhere it could be a part of another symbol.

use super::{HeadKind, Hit, Known, NoteHead, StaffFinder};
use crate::accidentals::{Accidental, AccidentalKind};
use crate::symbols::CleanStaff;

/// Whole notes in the measures without any note or rest, and those that belong to the same chord as other whole notes.
/// `starts`: where the music of each staff begins, `is_empty`: has a measure of a staff no rest?
pub(crate) fn wholes_in_empty_measures(
    staves: &[CleanStaff],
    heads: &[NoteHead],
    known: &Known,
    starts: &[f32],
    is_empty: impl Fn(usize, usize) -> bool,
) -> Vec<NoteHead> {
    let mut out = Vec::new();
    for (i, staff) in staves.iter().enumerate().filter(|(_, v)| !v.written && !v.is_coarse()) {
        let around = known.around(i);
        let finder = StaffFinder::new(staff, i, around.barlines.clone(), &around);
        let mut from = finder.first_x.max(starts[i]);
        for (measure, bar) in around.barlines.iter().enumerate() {
            let (left, right) = (from, bar.u0);
            from = bar.u1;
            // Small notes before it do not count.
            let own = |h: &&NoteHead| h.staff == i && h.measure == measure && h.size == 1.0;
            let others: Vec<&NoteHead> = heads.iter().filter(own).collect();
            let only_wholes = others.iter().all(|h| h.kind[0].value == HeadKind::Whole);
            if !only_wholes || !is_empty(i, measure) {
                continue;
            }
            let found = finder.torn_chord((left, right), others.first().map(|h| h.view.0));
            let clash = |h: &NoteHead| others.iter().any(|o| (o.step - h.step).abs() < 2);
            out.extend(
                found
                    .into_iter()
                    .filter(|h| !clash(h))
                    .map(|h| NoteHead { measure, ..h }),
            );
        }
    }
    out
}

impl StaffFinder<'_> {
    /// The clearest ring between two columns and those above and below it. `x`: where another one was found already.
    fn torn_chord(&self, (left, right): (f32, f32), x: Option<f32>) -> Vec<NoteHead> {
        const MIN_FIRST: f32 = 1.1;
        /// The rims of the others have the same place.
        const MIN_NEXT: f32 = 0.9;
        /// Horizontal distance within a chord, in staff spacings
        const SAME: f32 = 0.25;
        let s = self.s;
        let near = |a: f32, b: f32| (a - b).abs() < SAME * s;
        let (left, right) = match x {
            Some(x) => (x - SAME * s, x + SAME * s),
            None => (left + s, right - s),
        };
        let mut hits = self.torn_rings(left as i32..right as i32);
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        let Some(x) = x.or(hits.first().filter(|h| h.score >= MIN_FIRST).map(|h| h.x)) else {
            return Vec::new();
        };
        let mut chord: Vec<Hit> = Vec::new();
        for h in hits.into_iter().filter(|h| h.score >= MIN_NEXT && near(h.x, x)) {
            if chord.iter().all(|o| (o.step - h.step).abs() >= 2) {
                chord.push(h);
            }
        }
        // The rim and the white inside count the same.
        let note = |h: &Hit| {
            self.note(
                &Hit {
                    score: (h.score / 2.0).min(1.0),
                    ..*h
                },
                &self.whole,
                None,
            )
        };
        let to_page = |h: NoteHead| {
            let (x, y) = self.staff.geometry.to_page(h.x, h.y);
            NoteHead { x, y, ..h }
        };
        chord.iter().map(note).map(to_page).collect()
    }

    /// Places with thick sides and white in between, and at least the usual ledger lines. The quality is up to 2.
    fn torn_rings(&self, columns: std::ops::Range<i32>) -> Vec<Hit> {
        const MIN_RIM: f32 = 0.55;
        const MIN_WHITE: f32 = 0.5;
        const MAX_CORNER: f32 = 0.2;
        /// One side can touch a tie or an accidental.
        const MAX_SIDE: f32 = 0.2;
        const MAX_OTHER_SIDE: f32 = 0.55;
        /// A clear accidental right before a ring needs a note, so less of the ring has to be left.
        const MIN_SIGN: f32 = 0.5;
        const MIN_RIM_AT_SIGN: f32 = 0.35;
        const AT_SIGN: f32 = 0.3;
        let (s, t, cover) = (self.s, &self.whole, &self.staff.cover);
        // Not those of the key signature
        let signs = self.known.accidentals.iter().filter(|a| {
            let clear = a.kind != AccidentalKind::Flat && a.score >= MIN_SIGN;
            a.staff == self.index && clear && a.view[0] > columns.start as f32 - s
        });
        let signs: Vec<&Accidental> = signs.collect();
        let mut out = Vec::new();
        for step in self.steps.clone() {
            let middle = self.staff.step_y(step);
            if middle < 1.5 * s || middle > cover.height() as f32 - 1.5 * s {
                continue;
            }
            for (x, dy) in columns.clone().flat_map(|x| [-2.0, 0.0, 2.0].map(|dy| (x as f32, dy))) {
                let y = middle + dy;
                let walls = if step % 2 == 0 {
                    self.has_walls_beside_line(x, y, t)
                } else {
                    self.has_walls(x, y, t)
                };
                if !walls {
                    continue;
                }
                let mean = |area| cover.mean(x, y, area);
                let (rim, white) = (mean(&t.rim), 1.0 - mean(&t.core));
                let corner = mean(&t.left_corners).max(mean(&t.right_corners));
                let sides = [mean(&t.left), mean(&t.right)];
                let (free, crowded) = (sides[0].min(sides[1]), sides[0].max(sides[1]));
                let before = |a: &&Accidental| {
                    let apart = x - (a.view[0] + a.view[2]) / 2.0;
                    (a.step - step).abs() <= 1 && (1.2 * s..2.2 * s).contains(&apart)
                };
                let at_sign = signs.iter().any(before);
                let min_rim = if at_sign { MIN_RIM_AT_SIGN } else { MIN_RIM };
                let clear = rim >= min_rim && white >= MIN_WHITE && corner <= MAX_CORNER;
                if !clear || free > MAX_SIDE || crowded > MAX_OTHER_SIDE {
                    continue;
                }
                let score = rim + white - corner - free - 0.3 * crowded + if at_sign { AT_SIGN } else { 0.0 };
                let h = Hit { step, x, y, score };
                let on_sign = || self.known.on_sign(self.staff.geometry.to_page(x, y));
                if self.has_ledgers(&h, t) && self.has_ledger_ends(&h, t) && !on_sign() {
                    out.push(h);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accidentals::detect_accidentals;
    use crate::barlines::Barline;
    use crate::drawing::{Drawing, SPACING};

    /// Whole note without its lower edge
    fn torn(page: &mut Drawing, x: f32, step: i32) {
        let (y, s) = (page.y(step), SPACING);
        for degrees in (-35..=215).step_by(5) {
            let (sin, cos) = (degrees as f32).to_radians().sin_cos();
            let place = (x + 0.62 * s * cos, y - 0.42 * s * sin);
            page.line(place, place, (0.16 + 0.16 * cos.abs()) * s);
        }
        if step <= -6 {
            page.line((x - 1.4 * s, page.y(-6)), (x + 1.4 * s, page.y(-6)), 2.0);
        }
    }

    fn read(page: &Drawing, head: Option<HeadKind>) -> Vec<i32> {
        read_beside(page, head, 1.0)
    }

    /// The same with a head of this size in the measure
    fn read_beside(page: &Drawing, head: Option<HeadKind>, size: f32) -> Vec<i32> {
        let views = page.views();
        let bar = |x: f32| {
            let u = views[0].geometry.from_page(x, page.y(0)).0;
            Barline {
                staff: 0,
                x,
                y: page.y(0),
                kind: crate::barlines::BarlineKind::Single,
                u0: u - 1.5,
                u1: u + 1.5,
            }
        };
        let known = Known {
            barlines: vec![bar(600.0), bar(1100.0)],
            accidentals: detect_accidentals(&views, &[], false),
            ..Known::default()
        };
        let finder = StaffFinder::new(&views[0], 0, Vec::new(), &known);
        let (x, y) = (views[0].geometry.from_page(800.0, 0.0).0, views[0].step_y(1));
        let hit = Hit {
            step: 1,
            x,
            y,
            score: 1.0,
        };
        let heads: Vec<NoteHead> = head
            .map(|kind| {
                let mut head = finder.note(&hit, &finder.whole, None);
                (head.measure, head.size) = (1, size);
                head.kind[0].value = kind;
                head
            })
            .into_iter()
            .collect();
        let found = wholes_in_empty_measures(&views, &heads, &known, &[0.0], |_, _| true);
        assert!(found.iter().all(|h| (h.x - 800.0).abs() < 5.0 && h.measure == 1));
        found.iter().map(|h| h.step).collect()
    }

    #[test]
    fn torn_whole_notes_in_a_measure_of_their_own() {
        for step in [-7, -2, 0, 3] {
            let mut page = Drawing::staff();
            torn(&mut page, 800.0, step);
            assert_eq!(read(&page, None), [step]);
            assert_eq!(read(&page, Some(HeadKind::Filled)), []);
            // A grace note
            assert_eq!(read_beside(&page, Some(HeadKind::Filled), 0.6), [step]);
        }
    }

    #[test]
    fn torn_whole_note_behind_a_sign() {
        // Only both sides of the ring are left.
        let mut page = Drawing::staff();
        for degrees in [-20, -10, 0, 10, 20, 160, 170, 180, 190, 200] {
            let (sin, cos) = (degrees as f32).to_radians().sin_cos();
            let place = (800.0 + 0.62 * SPACING * cos, page.y(-3) - 0.42 * SPACING * sin);
            page.line(place, place, 0.3 * SPACING);
        }
        assert_eq!(read(&page, None), []);
        // This sign belongs to another note.
        page.sign(AccidentalKind::Sharp, 700.0, -3, 1.0);
        assert_eq!(read(&page, None), []);
        page.sign(AccidentalKind::Sharp, 800.0 - 1.6 * SPACING, -3, 1.0);
        assert_eq!(read(&page, None), [-3]);
    }

    #[test]
    fn torn_whole_notes_of_a_chord() {
        let mut page = Drawing::staff();
        torn(&mut page, 800.0, 1);
        torn(&mut page, 800.0, -7);
        torn(&mut page, 900.0, -3);
        assert_eq!(read(&page, Some(HeadKind::Whole)), [-7]);
        assert_eq!(read(&Drawing::staff(), None), []);
    }
}

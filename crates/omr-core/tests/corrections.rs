//! Corrects pages by hand, the way the editor does it, and compares the result with the original score.

use omr_core::corrections::{AccidentalAt, Change, Corrections, DynamicAt, Joint, NoteAt, RestAt, StaffFrame};
use omr_core::{
    AccidentalKind, BarlineKind, ClefKind, NoteHead, Page, Recognizer, Staff, StemDirection, confidence, to_musicxml,
};
use omr_testkit::score::{difference, notes};
use omr_testkit::{CASES, Page as Truth, TruthSign, load};

fn page(name: &str, case: &str) -> Truth {
    let distort = CASES.iter().find(|c| c.0 == case).expect("known case").1;
    distort(load(name))
}

/// Missing and additional notes and rests of the result.
fn errors(truth: &Truth, page: &Page) -> (usize, usize) {
    let found = notes(&to_musicxml(page));
    let measures = found.iter().map(|n| n.measure + 1).max().unwrap_or(0);
    let original: Vec<_> = notes(&truth.musicxml)
        .into_iter()
        .filter(|n| n.measure < measures)
        .collect();
    let (missing, extra) = difference(&original, &found);
    (missing.len(), extra.len())
}

fn on(staff: &Staff, x: f32) -> (f32, f32) {
    (x, staff.center_y(x))
}

/// What a user would do: compare each symbol with the page and put it right.
fn repair(truth: &Truth, page: &Page, by_hand: &mut Corrections) {
    let near = |x: f32, y: f32, u: f32, v: f32, s: f32| (x - u).hypot(y - v) < s;
    let spacing = |staff: usize, x: f32| page.staves[staff].spacing_at(x);

    let signs = |kind: TruthSign| match kind {
        TruthSign::Flat => AccidentalKind::Flat,
        TruthSign::Natural => AccidentalKind::Natural,
        TruthSign::Sharp => AccidentalKind::Sharp,
    };
    for a in &page.accidentals {
        let same = |t: &&omr_testkit::TruthAccidental| {
            near(t.x, t.y, a.x, a.y, 0.6 * spacing(a.staff, a.x)) && signs(t.kind) == a.kind && t.step == a.step
        };
        if truth.accidentals.iter().find(same).is_none() {
            by_hand.accidentals.push(Change {
                at: Some((a.x, a.y)),
                new: None,
            });
        }
    }
    for t in &truth.accidentals {
        let same = |a: &&omr_core::Accidental| {
            near(t.x, t.y, a.x, a.y, 0.6 * spacing(a.staff, a.x)) && signs(t.kind) == a.kind && t.step == a.step
        };
        if page.accidentals.iter().find(same).is_none() {
            let new = AccidentalAt {
                on: on(&page.staves[t.staff], t.x),
                step: t.step,
                kind: signs(t.kind),
            };
            by_hand.accidentals.push(Change {
                at: None,
                new: Some(new),
            });
        }
    }
    let alike = |t: &omr_testkit::TruthHead, h: &omr_core::NoteHead| {
        t.staff == h.staff && t.step == h.step && (t.x - h.x).abs() < 0.6 * spacing(h.staff, h.x)
    };
    for h in &page.heads {
        let Some(t) = truth.heads.iter().find(|t| alike(t, h)) else {
            by_hand.notes.push(Change {
                at: Some((h.x, h.y)),
                new: None,
            });
            continue;
        };
        if (t.value, t.dots) != (h.value, h.dots) {
            let new = NoteAt {
                on: on(&page.staves[h.staff], h.x),
                step: h.step,
                value: t.value,
                dots: t.dots,
                stem: h.stem,
                beam: h.beam,
                cue: h.size < 0.9,
            };
            by_hand.notes.push(Change {
                at: Some((h.x, h.y)),
                new: Some(new),
            });
        }
    }
    for t in &truth.heads {
        if page.heads.iter().any(|h| alike(t, h)) {
            continue;
        }
        let s = spacing(t.staff, t.x);
        let chord = page
            .heads
            .iter()
            .find(|h| h.staff == t.staff && (h.x - t.x).abs() < 0.8 * s);
        let up = if t.step < 0 {
            StemDirection::Up
        } else {
            StemDirection::Down
        };
        let new = NoteAt {
            on: on(&page.staves[t.staff], t.x),
            step: t.step,
            value: t.value,
            dots: t.dots,
            stem: chord.map_or(Some(up), |h| h.stem),
            beam: false,
            cue: false,
        };
        by_hand.notes.push(Change {
            at: None,
            new: Some(new),
        });
    }
}

/// Repairs a page, twice at most: a correction can bring up something new.
fn repaired(name: &str, case: &str) {
    let truth = page(name, case);
    let mut recognizer = Recognizer::new(&truth.image);
    let mut by_hand = Corrections::default();
    let mut result = recognizer.run(&by_hand);
    let before = errors(&truth, &result);
    for _ in 0..2 {
        repair(&truth, &result, &mut by_hand);
        result = recognizer.run(&by_hand);
    }
    let after = errors(&truth, &result);
    println!(
        "{name}/{case}: {before:?} -> {after:?} with {} changes",
        by_hand.notes.len() + by_hand.accidentals.len()
    );
    assert_eq!(after, (0, 0), "{name}/{case}");
    // The stored steps must not make a difference.
    let again = Recognizer::new(&truth.image).run(&by_hand);
    assert_eq!(to_musicxml(&again), to_musicxml(&result));
}

#[test]
fn repaired_ledger() {
    repaired("ledger", "scan");
}

#[test]
fn repaired_piano() {
    repaired("piano", "scan");
}

#[test]
fn repaired_piano_photo() {
    repaired("piano", "photo");
}

#[test]
fn repaired_rhythm() {
    repaired("rhythm", "scan");
}

#[test]
fn repaired_trio() {
    repaired("trio", "scan");
}

/// Wrong notes have to be among the least certain ones.
#[test]
fn confidence_points_at_errors() {
    for (name, case) in [("trio", "scan"), ("trio", "photo"), ("piano", "photo")] {
        let truth = page(name, case);
        let result = Recognizer::new(&truth.image).run(&Corrections::default());
        let sure = confidence(&result).notes;
        let right = |h: &NoteHead| {
            truth.heads.iter().any(|t| {
                let near = (t.x - h.x).abs() < 0.6 * result.staves[h.staff].spacing_at(h.x);
                near && (t.staff, t.step, t.value, t.dots) == (h.staff, h.step, h.value, h.dots)
            })
        };
        let doubtful = sure.iter().filter(|&&c| c <= 0.5).count();
        let errors: Vec<f32> = result
            .heads
            .iter()
            .zip(&sure)
            .filter(|(h, _)| !right(h))
            .map(|(_, c)| *c)
            .collect();
        println!(
            "{name}/{case}: errors {errors:.2?}, {doubtful} of {} notes doubtful",
            sure.len()
        );
        assert!(!errors.is_empty() && errors.iter().all(|&c| c <= 0.5));
        assert!((doubtful as f32) < 0.12 * sure.len() as f32);
    }
}

#[test]
fn staves_can_be_removed_and_drawn_roughly() {
    let truth = page("trio", "rotation+2");
    let mut recognizer = Recognizer::new(&truth.image);
    let first = recognizer.run(&Corrections::default());
    let staff = &first.staves[4];
    let middle = on(staff, (staff.x0 + staff.x1) / 2.0);
    let mut by_hand = Corrections::default();
    by_hand.staves.push(Change {
        at: Some(middle),
        new: None,
    });
    assert_eq!(recognizer.run(&by_hand).staves.len(), first.staves.len() - 1);

    let s = staff.spacing_at(staff.x0);
    let end = |x: f32, dy: f32| (x, staff.y_at(-2.0, x) + dy, staff.y_at(2.0, x) + dy);
    let frame = StaffFrame {
        left: end(staff.x0 + 2.0 * s, 0.6 * s),
        right: end(staff.x1 - 3.0 * s, -0.5 * s),
    };
    by_hand.staves.push(Change {
        at: None,
        new: Some(frame),
    });
    let drawn = recognizer.run(&by_hand);
    let new = &drawn.staves[4];
    for x in [staff.x0, middle.0, staff.x1] {
        assert!((new.center_y(x) - staff.center_y(x)).abs() < 0.1 * s);
    }
    assert!((new.x0 - staff.x0).abs() < 0.5 * s && (new.x1 - staff.x1).abs() < 0.5 * s);
    assert_eq!(errors(&truth, &drawn), errors(&truth, &first));

    // Moving an end afterwards is exact.
    let frame = StaffFrame {
        left: end(staff.x0, 3.0),
        right: end(staff.x1, 0.0),
    };
    by_hand.staves.push(Change {
        at: Some(middle),
        new: Some(frame),
    });
    let moved = recognizer.run(&by_hand);
    let new = &moved.staves[4];
    assert!((new.y_at(-2.0, staff.x0) - frame.left.1).abs() < 0.1);
    assert!((new.y_at(2.0, staff.x1) - frame.right.2).abs() < 0.1);
}

#[test]
fn barlines_go_through_the_whole_system() {
    let truth = page("trio", "rotation+5");
    let mut recognizer = Recognizer::new(&truth.image);
    let first = recognizer.run(&Corrections::default());
    let bars: Vec<_> = first.barlines.iter().filter(|b| b.staff == 4).copied().collect();
    let mut by_hand = Corrections::default();
    by_hand.barlines.push(Change {
        at: Some((bars[1].x, bars[1].y)),
        new: None,
    });
    let removed = recognizer.run(&by_hand);
    assert_eq!(removed.barlines.len(), first.barlines.len() - 3);

    let new = (
        on(
            &first.staves[3],
            first.barlines.iter().filter(|b| b.staff == 3).nth(1).unwrap().x,
        ),
        bars[1].kind,
    );
    by_hand.barlines.push(Change {
        at: None,
        new: Some(new),
    });
    let added = recognizer.run(&by_hand);
    assert_eq!(to_musicxml(&added), to_musicxml(&first));

    by_hand.barlines.push(Change {
        at: Some((bars[1].x, bars[1].y)),
        new: Some((new.0, BarlineKind::RepeatEnd)),
    });
    let changed = to_musicxml(&recognizer.run(&by_hand));
    assert_eq!(changed.matches("<repeat direction=\"backward\"/>").count(), 3);
}

#[test]
fn signatures_joints_and_texts() {
    let truth = page("piano", "clean");
    let mut recognizer = Recognizer::new(&truth.image);
    let first = recognizer.run(&Corrections::default());
    let place = |i: usize| on(&first.staves[i], first.staves[i].x0 + 50.0);
    let mut by_hand = Corrections::default();
    by_hand.keys.push((place(2), -5));
    let keys = recognizer.run(&by_hand).keys;
    assert_eq!((keys[0], keys[1], keys[2]), (first.keys[0], -5, first.keys[2]));
    by_hand.clefs.push((place(1), ClefKind::C, 2));
    by_hand.meter = Some(Some((3, 2, None)));
    by_hand.titles.title = "Cats & Dogs".into();
    by_hand.titles.parts = vec!["Organ".into()];
    let result = recognizer.run(&by_hand);
    assert_eq!((result.clefs[1].middle(), result.keys[1]), (26, -5));
    assert_eq!(result.rhythm.length, Some(384));
    let xml = to_musicxml(&result);
    for text in [
        "<beats>3</beats><beat-type>2</beat-type>",
        "<work-title>Cats &amp; Dogs</work-title>",
        "<part-name>Organ</part-name>",
        "<sign>C</sign><line>4</line>",
        "<fifths>-5</fifths>",
    ] {
        assert!(xml.contains(text), "{text}");
    }
    by_hand.joints = (0..first.staves.len())
        .step_by(2)
        .map(|i| (place(i), Joint::System))
        .collect();
    let apart = recognizer.run(&by_hand);
    assert!(apart.systems.iter().all(|s| s.parts.len() == 2));
}

#[test]
fn rests_and_dynamics() {
    let truth = page("rhythm", "clean");
    let mut recognizer = Recognizer::new(&truth.image);
    let first = recognizer.run(&Corrections::default());
    let rest = first.rests.iter().find(|r| r.value == 4).unwrap();
    let staff = &first.staves[rest.staff];
    let at = Some((rest.x, rest.y));
    let mut by_hand = Corrections::default();
    by_hand.rests.push(Change { at, new: None });
    assert_eq!(recognizer.run(&by_hand).rests.len(), first.rests.len() - 1);
    let new = RestAt {
        on: on(staff, rest.x),
        step: 0,
        value: 4,
        dots: rest.dots,
    };
    by_hand.rests.push(Change {
        at: None,
        new: Some(new),
    });
    assert_eq!(errors(&truth, &recognizer.run(&by_hand)), (0, 0));

    let mark = |mark: &str| DynamicAt {
        on: on(staff, rest.x),
        y: staff.y_at(4.0, rest.x),
        mark: mark.into(),
    };
    by_hand.dynamics.push(Change {
        at: None,
        new: Some(mark("ff")),
    });
    let found = recognizer.run(&by_hand).dynamics;
    let place = found.iter().find(|d| d.mark == "ff").map(|d| (d.x, d.y));
    by_hand.dynamics.push(Change {
        at: place,
        new: Some(mark("mp")),
    });
    let found = recognizer.run(&by_hand);
    assert_eq!(found.dynamics.len(), first.dynamics.len() + 1);
    assert!(to_musicxml(&found).contains("<mp/>"));
}

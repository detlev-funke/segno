//! Corrects pages by hand, the way the editor does it, and compares the result with the original score.

mod directions;
mod repeats;

use omr_core::corrections::{
    AccidentalAt, ArticulationAt, Change, ChordAt, ClefAt, Corrections, CurveAt, DynamicAt, HairpinAt, Joint, NoteAt,
    OctaveAt, PedalAt, RestAt, StaffFrame, SyllableAt, TrillLineAt,
};
use omr_core::{
    AccidentalKind, ArticulationKind, BREATH, BarlineKind, ChordSymbol, ClefKind, CurveKind, Fit, Grace, HairpinKind,
    NoteHead, Page, Recognizer, Staff, StemDirection, Syllabic, Syllable, chord_places, confidence, recognize, sounds,
    to_musicxml,
};
use omr_testkit::score::{chord_symbols, curves, difference, lyrics, notes};
use omr_testkit::{CASES, Page as Truth, TruthCurveKind, TruthSign, load};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

fn page(name: &str, case: &str) -> Truth {
    let distort = CASES.iter().find(|c| c.0 == case).expect("known case").1;
    distort(load(name))
}

/// The page, a recognizer that has read it once without corrections, and what it found. Several tests correct the same
/// pages, so each page is read only once.
fn start(name: &str, case: &str) -> (Truth, Recognizer, Page) {
    type Known = HashMap<(String, String), Arc<OnceLock<(Recognizer, Page)>>>;
    static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
    let truth = page(name, case);
    let known = {
        let mut all = KNOWN.lock().unwrap();
        let key = (name.to_owned(), case.to_owned());
        all.get_or_insert_default().entry(key).or_default().clone()
    };
    let read = || {
        let mut recognizer = Recognizer::new(&truth.image);
        let first = recognizer.run(&Corrections::default());
        (recognizer, first)
    };
    let (recognizer, first) = known.get_or_init(read).clone();
    (truth, recognizer, first)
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
                triplet: false,
                grace: h.grace,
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
            triplet: false,
            grace: None,
        };
        by_hand.notes.push(Change {
            at: None,
            new: Some(new),
        });
    }
}

/// Repairs a page, twice at most: a correction can bring up something new.
fn repaired(name: &str, case: &str) {
    let (truth, mut recognizer, mut result) = start(name, case);
    let mut by_hand = Corrections::default();
    let before = errors(&truth, &result);
    for _ in 0..2 {
        let known = by_hand.clone();
        repair(&truth, &result, &mut by_hand);
        if by_hand == known {
            break;
        }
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

/// How sure the recognition is about each wrong note, and the share of doubtful notes on the page.
fn wrong_notes(name: &str, cases: &[&str]) -> (Vec<f32>, f32) {
    let distort = |p, c: &&str| CASES.iter().find(|k| k.0 == *c).expect("known case").1(p);
    let (truth, result) = match cases {
        [case] => {
            let (truth, _, first) = start(name, case);
            (truth, first)
        }
        _ => {
            let truth = cases.iter().fold(load(name), distort);
            let result = recognize(&truth.image);
            (truth, result)
        }
    };
    let sure = confidence(&result).notes;
    let right = |h: &NoteHead| {
        truth.heads.iter().any(|t| {
            let near = (t.x - h.x).abs() < 0.6 * result.staves[h.staff].spacing_at(h.x);
            near && (t.staff, t.step, t.value, t.dots) == (h.staff, h.step, h.value, h.dots)
        })
    };
    let doubtful = sure.iter().filter(|&&c| c <= 0.5).count();
    let notes = result.heads.iter().zip(&sure);
    let errors: Vec<f32> = notes.filter(|(h, _)| !right(h)).map(|(_, c)| *c).collect();
    println!(
        "{name}/{cases:?}: errors {errors:.2?}, {doubtful} of {} notes doubtful",
        sure.len()
    );
    (errors, doubtful as f32 / sure.len() as f32)
}

/// Wrong notes have to be among the least certain ones.
#[test]
fn confidence_points_at_errors() {
    for (name, case) in [
        ("trio", "scan"),
        ("trio", "photo"),
        ("piano", "photo"),
        ("rhythm", "scan"),
    ] {
        let (errors, doubtful) = wrong_notes(name, &[case]);
        assert!(errors.iter().all(|&c| c <= 0.5));
        assert!(doubtful < 0.12);
    }
}

/// On small, poor images there are enough wrong notes to see whether most of them are doubtful.
#[test]
fn confidence_on_poor_images() {
    let mut errors = Vec::new();
    for name in ["trio", "piano", "rhythm"] {
        for case in ["scan", "photo"] {
            let (wrong, doubtful) = wrong_notes(name, &["150dpi", case]);
            assert!(doubtful < 0.2);
            errors.extend(wrong);
        }
    }
    assert!(!errors.is_empty(), "these pages no longer test anything");
    let found = errors.iter().filter(|&&c| c <= 0.5).count();
    assert!(
        3 * found >= 2 * errors.len(),
        "only {found} of {} wrong notes are doubtful",
        errors.len()
    );
}

#[test]
fn staves_can_be_removed_and_drawn_roughly() {
    let (truth, mut recognizer, first) = start("trio", "rotation+2");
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
        single: None,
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
        single: None,
    };
    by_hand.staves.push(Change {
        at: Some(middle),
        new: Some(frame),
    });
    let moved = recognizer.run(&by_hand);
    let new = &moved.staves[4];
    assert!((new.y_at(-2.0, staff.x0) - frame.left.1).abs() < 0.1);
    assert!((new.y_at(2.0, staff.x1) - frame.right.2).abs() < 0.1);

    // The number of its lines stays when it is moved again.
    for (single, expected) in [(Some(true), true), (None, true), (Some(false), false)] {
        by_hand.staves.push(Change {
            at: Some(middle),
            new: Some(StaffFrame { single, ..frame }),
        });
        let read = recognizer.run(&by_hand);
        assert_eq!(read.staves[4].single, expected);
        assert_eq!(read.clefs[4].kind == ClefKind::Percussion, expected);
    }
}

/// What the recognizer keeps from other runs must not change the result.
#[test]
fn without_corrections_everything_is_as_before() {
    let (_, mut recognizer, first) = start("slurs", "clean");
    let mut by_hand = Corrections::default();
    by_hand.staves.push(Change {
        at: Some(on(&first.staves[0], first.staves[0].x0 + 50.0)),
        new: None,
    });
    assert_eq!(recognizer.run(&by_hand).staves.len(), first.staves.len() - 1);
    let again = recognizer.run(&Corrections::default());
    assert!(format!("{again:?}") == format!("{first:?}"));
}

#[test]
fn barlines_go_through_the_whole_system() {
    let (_, mut recognizer, first) = start("trio", "rotation+5");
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
fn clef_changes() {
    let (_, mut recognizer, first) = start("melody", "clean");
    assert!(first.clef_changes.is_empty());
    let staff = &first.staves[0];
    let middle = (staff.x0 + staff.x1) / 2.0;
    let mut by_hand = Corrections::default();
    by_hand.clef_changes.push(Change {
        at: None,
        new: Some(ClefAt {
            on: on(staff, middle),
            clef: (ClefKind::F, 2, 0),
        }),
    });
    let changed = recognizer.run(&by_hand);
    let moved = |p: &Page| -> Vec<i32> { sounds(p).iter().map(|s| s.pitch).collect() };
    for ((before, after), h) in moved(&first).iter().zip(moved(&changed)).zip(&changed.heads) {
        let expected = if h.staff == 0 && h.x > middle {
            before - 12
        } else {
            *before
        };
        assert_eq!(after, expected);
    }
    // The next line starts with the old clef again.
    let clefs = |p: &Page| to_musicxml(p).matches("<clef ").count();
    assert_eq!(clefs(&changed), clefs(&first) + 2);
    let place = (middle, staff.center_y(middle));
    by_hand.clef_changes.push(Change {
        at: Some(place),
        new: None,
    });
    assert_eq!(to_musicxml(&recognizer.run(&by_hand)), to_musicxml(&first));
}

/// With a small 8 below the clef, all notes of the line sound an octave lower.
#[test]
fn tenor_clefs() {
    let (_, mut recognizer, first) = start("melody", "clean");
    assert_eq!(first.clefs[0].octave, 0);
    let mut by_hand = Corrections::default();
    let staff = &first.staves[0];
    by_hand.clefs.push((on(staff, staff.x0 + 50.0), (ClefKind::G, -2, -1)));
    let changed = recognizer.run(&by_hand);
    let pitches = |p: &Page| -> Vec<i32> { sounds(p).iter().map(|s| s.pitch).collect() };
    for ((before, after), h) in pitches(&first).iter().zip(pitches(&changed)).zip(&changed.heads) {
        // An octave has 7 steps.
        assert_eq!(after, before - if h.staff == 0 { 7 } else { 0 });
    }
    assert!(!to_musicxml(&first).contains("clef-octave-change"));
    let lower = "<clef-octave-change>-1</clef-octave-change>";
    assert_eq!(to_musicxml(&changed).matches(lower).count(), 1);
}

#[test]
fn signatures_joints_and_texts() {
    let (_, mut recognizer, first) = start("piano", "clean");
    let place = |i: usize| on(&first.staves[i], first.staves[i].x0 + 50.0);
    let mut by_hand = Corrections::default();
    by_hand.keys.push((place(2), -5));
    let keys = recognizer.run(&by_hand).keys;
    assert_eq!((keys[0], keys[1], keys[2]), (first.keys[0], -5, first.keys[2]));
    by_hand.clefs.push((place(1), (ClefKind::C, 2, 0)));
    by_hand.meter = Some(Some((3, 2, None)));
    by_hand.titles.title = "Cats & Dogs".into();
    by_hand.titles.parts = vec!["Organ".into()];
    let result = recognizer.run(&by_hand);
    assert_eq!((result.clefs[1].middle(), result.keys[1]), (26, -5));
    assert_eq!(result.rhythm.length, Some(1152));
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
    let (truth, mut recognizer, first) = start("rhythm", "clean");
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
        triplet: false,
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

#[test]
fn hairpins() {
    let (_, mut recognizer, first) = start("slurs", "clean");
    let wedges = |p: &Page, kind: &str| to_musicxml(p).matches(&format!("<wedge type=\"{kind}\"")).count();
    let counts = |p: &Page| ["crescendo", "diminuendo", "stop"].map(|k| wedges(p, k));
    assert_eq!(counts(&first), [3, 2, 5]);

    let old = first.hairpins[0];
    let staff = &first.staves[old.staff];
    let mut by_hand = Corrections::default();
    by_hand.hairpins.push(Change {
        at: Some(old.middle()),
        new: Some(HairpinAt {
            on: on(staff, old.from.0),
            kind: HairpinKind::Diminuendo,
            from: old.from,
            to: old.to,
        }),
    });
    let turned = recognizer.run(&by_hand);
    assert_eq!(counts(&turned), [2, 3, 5]);
    by_hand.hairpins.push(Change {
        at: Some(old.middle()),
        new: None,
    });
    let without = recognizer.run(&by_hand);
    assert_eq!(counts(&without), [2, 2, 4]);
    assert_eq!(without.curves.len(), first.curves.len());
}

#[test]
fn octave_lines() {
    let (_, mut recognizer, first) = start("ornaments", "clean");
    let starts = |p: &Page, kind: &str| {
        let tag = format!("<octave-shift type=\"{kind}\"");
        to_musicxml(p).matches(&tag).count()
    };
    let counts = |p: &Page| ["down", "up", "stop"].map(|k| starts(p, k));
    let before = counts(&first);
    // One of them goes over a line break: two lines on the page, but only one in the music.
    assert_eq!(before, [3, 3, 6]);
    assert_eq!(first.octaves.len(), 7);

    let old = first.octaves[0];
    let mut by_hand = Corrections::default();
    by_hand.octaves.push(Change {
        at: Some(old.middle()),
        new: None,
    });
    let without = recognizer.run(&by_hand);
    let [down, up, stop] = before;
    let less = if old.above {
        [down - 1, up, stop - 1]
    } else {
        [down, up - 1, stop - 1]
    };
    assert_eq!(counts(&without), less);
    assert_eq!(without.heads.len(), first.heads.len());

    // Setting it by hand gives the same as recognizing it.
    by_hand.octaves[0].new = Some(OctaveAt {
        on: on(&first.staves[old.staff], old.from.0),
        above: old.above,
        from: old.from,
        to: old.to,
    });
    let again = recognizer.run(&by_hand);
    assert!(again.octaves.iter().any(|o| o.manual));
    assert_eq!(to_musicxml(&again), to_musicxml(&first));
}

#[test]
fn pedal_brackets() {
    let (_, mut recognizer, first) = start("piano", "clean");
    let counts = |p: &Page| {
        let xml = to_musicxml(p);
        ["start", "change", "stop"].map(|k| xml.matches(&format!("<pedal type=\"{k}\" line=\"yes\"")).count())
    };
    assert_eq!(counts(&first), [0; 3]);
    let staff = &first.staves[1];
    let (x0, x1) = (staff.x0 + 150.0, (staff.x0 + staff.x1) / 2.0);
    let y = staff.y_at(5.0, x0);
    let s = staff.spacing_at(x0);
    let mut by_hand = Corrections::default();
    by_hand.pedal_lines.push(Change {
        at: None,
        new: Some(PedalAt {
            on: on(staff, x0),
            from: (x0, y),
            to: (x1, y),
            // The last one is dropped at the end of the bracket.
            changes: vec![(x0 + x1) / 2.0, x1 - 0.2 * s],
            opens: true,
            closes: true,
        }),
    });
    let changed = recognizer.run(&by_hand);
    assert_eq!(counts(&changed), [1, 1, 1]);
    assert_eq!(changed.pedal_lines[0].staff, 1);
    by_hand.pedal_lines.push(Change {
        at: Some(changed.pedal_lines[0].middle()),
        new: None,
    });
    assert_eq!(to_musicxml(&recognizer.run(&by_hand)), to_musicxml(&first));
}

#[test]
fn wavy_lines_of_trills() {
    let (_, mut recognizer, first) = start("piano", "clean");
    let staff = &first.staves[0];
    let s = staff.spacing_at(staff.x0);
    let mut heads: Vec<&NoteHead> = first.heads.iter().filter(|h| h.staff == 0).collect();
    heads.sort_by(|a, b| a.x.total_cmp(&b.x));
    let close = |w: &&[&NoteHead]| (2.0 * s..3.2 * s).contains(&(w[1].x - w[0].x));
    let pair = heads.windows(2).find(close).unwrap();
    let (a, b) = (pair[0], pair[1]);
    // It begins closer to the second note, but behind the letters above the first one.
    let from = (b.x - 0.95 * s, a.y - 6.0 * s);
    let line = |x: f32| TrillLineAt {
        on: on(staff, from.0),
        from,
        to: (x, from.1),
        opens: true,
        closes: true,
    };
    let ends = |p: &Page| {
        let xml = to_musicxml(p);
        ["start", "stop"].map(|k| {
            let tag = format!("<wavy-line type=\"{k}\"");
            let mut notes = xml.split("<note ").skip(1).filter(|n| n.contains(&tag));
            let id = notes.next().and_then(|n| n.split('"').nth(1)).map(str::to_owned);
            assert!(notes.next().is_none());
            id
        })
    };
    let mut by_hand = Corrections::default();
    by_hand.articulations.push(Change {
        at: None,
        new: Some(ArticulationAt {
            on: on(staff, a.x),
            y: from.1,
            kind: ArticulationKind::Trill,
        }),
    });
    let letters = recognizer.run(&by_hand);
    assert_eq!(ends(&letters), [None, None]);
    by_hand.trill_lines.push(Change {
        at: None,
        new: Some(line(b.x + 0.5 * s)),
    });
    let short = recognizer.run(&by_hand);
    let head = |p: &Page| p.heads[p.trill_lines[0].head].x;
    assert!((head(&short) - a.x).abs() < 0.5 * s && short.trill_lines[0].staff == 0);
    // Longer by its end
    by_hand.trill_lines.push(Change {
        at: Some(short.trill_lines[0].middle()),
        new: Some(line(staff.x1)),
    });
    let long = recognizer.run(&by_hand);
    assert_eq!((long.trill_lines.len(), head(&long)), (1, head(&short)));
    let ([begin, end], [same, farther]) = (ends(&short), ends(&long));
    assert!(begin.is_some() && begin == same && end != farther && farther.is_some());
    by_hand.trill_lines.push(Change {
        at: Some(long.trill_lines[0].middle()),
        new: None,
    });
    assert_eq!(to_musicxml(&recognizer.run(&by_hand)), to_musicxml(&letters));
}

#[test]
fn arpeggios() {
    let (_, mut recognizer, first) = start("ornaments", "clean");
    let count = |p: &Page| {
        let own = p.articulations.iter();
        own.filter(|a| a.kind == ArticulationKind::Arpeggio).count()
    };
    let old = first
        .articulations
        .iter()
        .find(|a| a.kind == ArticulationKind::Arpeggio);
    let old = *old.expect("an arpeggio");
    let mut by_hand = Corrections::default();
    by_hand.articulations.push(Change {
        at: Some((old.x, old.y)),
        new: None,
    });
    let without = recognizer.run(&by_hand);
    assert_eq!(count(&without), count(&first) - 1);
    let in_xml = |p: &Page| to_musicxml(p).matches("<arpeggiate").count();
    assert!(in_xml(&without) < in_xml(&first));

    let head = &first.heads[old.head.expect("a chord")];
    by_hand.articulations[0].new = Some(ArticulationAt {
        on: on(&first.staves[old.staff], head.x),
        y: head.y,
        kind: ArticulationKind::Arpeggio,
    });
    let again = recognizer.run(&by_hand);
    assert_eq!(in_xml(&again), in_xml(&first));
}

#[test]
fn articulations() {
    let (_, mut recognizer, first) = start("marks", "clean");
    let count = |p: &Page, kind| p.articulations.iter().filter(|a| a.kind == kind).count();
    let in_xml = |p: &Page, tag: &str| to_musicxml(p).matches(&format!("<{tag}")).count();
    use ArticulationKind::{Accent, Fermata, Staccato};
    let (accents, dots, fermatas) = (count(&first, Accent), count(&first, Staccato), count(&first, Fermata));
    assert!(accents > 0 && dots > 0);
    let old = first.articulations.iter().find(|a| a.kind == Accent).unwrap();
    let staff = &first.staves[old.staff];
    let at = |x: f32, y: f32, kind| ArticulationAt {
        on: on(staff, x),
        y,
        kind,
    };

    // Another kind, still at its note
    let mut by_hand = Corrections::default();
    by_hand.articulations.push(Change {
        at: Some((old.x, old.y)),
        new: Some(at(old.x, old.y, Staccato)),
    });
    let changed = recognizer.run(&by_hand);
    assert_eq!(
        (count(&changed, Accent), count(&changed, Staccato)),
        (accents - 1, dots + 1)
    );
    let new = changed.articulations.iter().find(|a| a.manual).unwrap();
    assert_eq!((new.head, new.rest, new.above), (old.head, old.rest, old.above));

    // A fermata a little beside a note without marks belongs to that note
    let bare = |h: &&NoteHead| {
        h.staff == old.staff
            && !first
                .articulations
                .iter()
                .any(|a| a.staff == h.staff && (a.x - h.x).abs() < 30.0)
    };
    let note = first.heads.iter().find(bare).unwrap();
    let s = staff.spacing_at(note.x);
    let fermata = Change {
        at: None,
        new: Some(at(note.x + 0.4 * s, note.y - 5.0 * s, Fermata)),
    };
    by_hand.articulations.push(fermata);
    let held = recognizer.run(&by_hand);
    assert_eq!(count(&held, Fermata), fermatas + 1);
    assert_eq!(
        in_xml(&held, "fermata type=\"upright\""),
        in_xml(&first, "fermata type=\"upright\"") + 1
    );
    let new = held
        .articulations
        .iter()
        .find(|a| a.manual && a.kind == Fermata)
        .unwrap();
    let head = &held.heads[new.head.unwrap()];
    assert!(new.above && (head.x - note.x).abs() < 0.5 * s, "{new:?}");

    // The same mark twice at a note is one
    by_hand.articulations.push(fermata);
    assert_eq!(count(&recognizer.run(&by_hand), Fermata), fermatas + 1);

    by_hand.articulations = vec![Change {
        at: Some((old.x, old.y)),
        new: None,
    }];
    let without = recognizer.run(&by_hand);
    assert_eq!(count(&without, Accent), accents - 1);
    assert_eq!(in_xml(&without, "accent"), in_xml(&first, "accent") - 1);
    assert_eq!(without.heads.len(), first.heads.len());
}

#[test]
fn ornaments() {
    let (_, mut recognizer, first) = start("marks", "clean");
    // Two neighboring notes of a measure with enough room between them
    let next = |a: &NoteHead| {
        let own = first.heads.iter();
        let own = own.filter(|b| b.staff == a.staff && b.x > a.x + 1.0 && b.measure == a.measure);
        own.min_by(|a, b| a.x.total_cmp(&b.x))
    };
    let wide = |a: &NoteHead, b: &NoteHead| b.x - a.x > 3.0 * first.staves[a.staff].spacing_at(a.x);
    let pair = first
        .heads
        .iter()
        .find_map(|a| Some((a, next(a).filter(|b| wide(a, b))?)));
    let (a, b) = pair.expect("two notes");
    let staff = &first.staves[a.staff];
    let put = |x: f32, y: f32, kind| Change {
        at: None,
        new: Some(ArticulationAt {
            on: on(staff, x),
            y,
            kind,
        }),
    };
    let mut by_hand = Corrections::default();
    let above = staff.y_at(-2.0, a.x);
    by_hand.articulations.push(put(a.x, above, ArticulationKind::Trill));
    let between = ((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    by_hand
        .articulations
        .push(put(between.0, between.1, ArticulationKind::Tremolo));
    let xml = to_musicxml(&recognizer.run(&by_hand));
    let count = |tag: &str| xml.matches(tag).count();
    assert_eq!(count("<trill-mark"), 1);
    assert_eq!(count("<tremolo type=\"start\">3"), 1);
    assert_eq!(count("<tremolo type=\"stop\">3"), 1);
    // At its stem, it belongs to a single note.
    by_hand.articulations.truncate(1);
    by_hand.articulations.push(put(b.x, b.y, ArticulationKind::Tremolo));
    let xml = to_musicxml(&recognizer.run(&by_hand));
    assert_eq!(xml.matches("<tremolo type=\"single\">3").count(), 1);
}

#[test]
fn breath_marks() {
    let (_, mut recognizer, first) = start("melody", "clean");
    let count = |r: &Page| r.dynamics.iter().filter(|d| d.mark == BREATH).count();
    let in_xml = |r: &Page| to_musicxml(r).matches("<breath-mark").count();
    let breath = first.dynamics.iter().find(|d| d.mark == BREATH).unwrap();
    assert_eq!(in_xml(&first), count(&first));

    let mut by_hand = Corrections::default();
    by_hand.dynamics.push(Change {
        at: Some((breath.x, breath.y)),
        new: None,
    });
    let without = recognizer.run(&by_hand);
    assert_eq!(
        (count(&without), in_xml(&without)),
        (count(&first) - 1, in_xml(&first) - 1)
    );

    let staff = &first.staves[breath.staff];
    by_hand.dynamics.push(Change {
        at: None,
        new: Some(DynamicAt {
            on: on(staff, breath.x),
            y: breath.y,
            mark: BREATH.into(),
        }),
    });
    let again = recognizer.run(&by_hand);
    assert_eq!((count(&again), in_xml(&again)), (count(&first), in_xml(&first)));
}

/// Corrections neither lose grace notes nor give them time.
#[test]
fn grace_notes() {
    let (_, mut recognizer, first) = start("graces", "clean");
    let counts = |p: &Page| {
        let xml = to_musicxml(p);
        let count = |g: Grace| p.heads.iter().filter(|h| h.grace == Some(g)).count();
        assert_eq!(xml.matches("<grace").count(), count(Grace::Plain) + count(Grace::Slash));
        assert_eq!(xml.matches("<grace slash=\"yes\"").count(), count(Grace::Slash));
        assert!(p.rhythm.measures.iter().all(|m| m.fit != Fit::Wrong));
        [count(Grace::Plain), count(Grace::Slash)]
    };
    let [plain, slash] = counts(&first);
    assert!(plain > 0 && slash > 0);

    // One moves up a step, one loses its stroke, and one is removed.
    let graces: Vec<&NoteHead> = first.heads.iter().filter(|h| h.grace == Some(Grace::Slash)).collect();
    let same = |h: &NoteHead| NoteAt {
        on: on(&first.staves[h.staff], h.x),
        step: h.step,
        value: h.value,
        dots: h.dots,
        stem: h.stem,
        beam: h.beam,
        cue: true,
        triplet: false,
        grace: h.grace,
    };
    let moved = NoteAt {
        step: graces[0].step + 1,
        ..same(graces[0])
    };
    let turned = NoteAt {
        grace: Some(Grace::Plain),
        ..same(graces[1])
    };
    let mut by_hand = Corrections::default();
    for (h, new) in graces.iter().zip([Some(moved), Some(turned), None]) {
        by_hand.notes.push(Change {
            at: Some((h.x, h.y)),
            new,
        });
    }
    assert_eq!(counts(&recognizer.run(&by_hand)), [plain + 1, slash - 2]);
}

#[test]
fn ties_and_slurs() {
    let (truth, mut recognizer, first) = start("slurs", "clean");
    let measures = truth.barlines.len() / truth.signature.clefs.len();
    let mut original = curves(&truth.musicxml);
    original.retain(|c| c.to.0 < measures);
    let head = |i: usize| {
        let t = &truth.heads[i];
        let same = |h: &NoteHead| h.staff == t.staff && h.step == t.step && (h.x - t.x).abs() < 7.0;
        first
            .heads
            .iter()
            .position(same)
            .expect("all heads of this page are found")
    };
    let known: Vec<_> = truth
        .curves
        .iter()
        .filter_map(|c| Some((c.kind == TruthCurveKind::Tie, head(c.from?), head(c.to?), c.above)))
        .collect();
    let center = |i: usize| (first.heads[i].x, first.heads[i].y);
    let near = |a: usize, b: usize| {
        let (a, b) = (&first.heads[a], &first.heads[b]);
        a.staff == b.staff && (a.x - b.x).abs() < 18.0
    };

    // Removing all and drawing them by hand gives the original score.
    let mut by_hand = Corrections::default();
    for c in &first.curves {
        by_hand.curves.push(Change {
            at: Some(c.middle()),
            new: None,
        });
    }
    let none = recognizer.run(&by_hand);
    assert_eq!((none.curves.len(), curves(&to_musicxml(&none))), (0, Vec::new()));
    for &(tie, from, to, above) in &known {
        let kind = if tie { CurveKind::Tie } else { CurveKind::Slur };
        let (from, to) = (center(from), center(to));
        by_hand.curves.push(Change {
            at: None,
            new: Some(CurveAt {
                kind,
                dashed: false,
                above,
                from,
                to,
            }),
        });
    }
    let drawn = recognizer.run(&by_hand);
    assert_eq!(
        difference(&original, &curves(&to_musicxml(&drawn))),
        (Vec::new(), Vec::new())
    );
    assert_eq!(errors(&truth, &drawn), (0, 0));

    // Only correcting what is wrong does as well. Nothing may be wrong, so the first curve is always replaced.
    let mut by_hand = Corrections::default();
    let mut missing = known.clone();
    for (i, c) in first.curves.iter().enumerate() {
        let same = |k: &(bool, usize, usize, Option<bool>)| {
            k.0 == (c.kind == CurveKind::Tie) && near(k.1, c.from) && near(k.2, c.to) && (!k.0 || k.1 == c.from)
        };
        match missing.iter().position(same).filter(|_| i > 0) {
            Some(i) => drop(missing.remove(i)),
            None => by_hand.curves.push(Change {
                at: Some(c.middle()),
                new: None,
            }),
        }
    }
    for (tie, from, to, above) in missing {
        let kind = if tie { CurveKind::Tie } else { CurveKind::Slur };
        let (from, to) = (center(from), center(to));
        by_hand.curves.push(Change {
            at: None,
            new: Some(CurveAt {
                kind,
                dashed: false,
                above,
                from,
                to,
            }),
        });
    }
    println!("{} changes", by_hand.curves.len());
    assert!((1..6).contains(&by_hand.curves.len()));
    let repaired = recognizer.run(&by_hand);
    assert_eq!(
        difference(&original, &curves(&to_musicxml(&repaired))),
        (Vec::new(), Vec::new())
    );

    // Different pitches cannot be tied, and a removed note takes its curves with it.
    let slur = first.curves.iter().find(|c| {
        let step = |h: usize| first.heads[h].step;
        c.kind == CurveKind::Slur && step(c.from) != step(c.to)
    });
    let slur = slur.expect("page with slurs");
    let mut by_hand = Corrections::default();
    by_hand.curves.push(Change {
        at: Some(slur.middle()),
        new: Some(CurveAt {
            kind: CurveKind::Tie,
            dashed: false,
            above: Some(slur.above),
            from: center(slur.to),
            to: center(slur.from),
        }),
    });
    assert_eq!(to_musicxml(&recognizer.run(&by_hand)), to_musicxml(&first));
    by_hand.notes.push(Change {
        at: Some(center(slur.from)),
        new: None,
    });
    assert!(recognizer.run(&by_hand).curves.iter().all(|c| !c.manual));
}

#[test]
fn numbers_of_verses() {
    let (truth, mut recognizer, first) = start("lyrics", "clean");
    assert!(first.lyrics.iter().all(|s| s.number.is_none()));
    let old = first.lyrics.iter().find(|s| s.staff == 0 && s.verse == 0).unwrap();
    let mut by_hand = Corrections::default();
    let numbered = |number: Option<&str>| {
        let mut change = syllable(&first, Some(old), old.head.unwrap(), 0, &old.text, old.hyphen);
        change.new.as_mut().unwrap().number = number.map(Into::into);
        change
    };
    by_hand.lyrics.push(numbered(Some(" 1. ")));
    let page = recognizer.run(&by_hand);
    let new = page.lyrics.iter().find(|s| s.number.is_some()).unwrap();
    let number = new.number.as_ref().unwrap();
    assert_eq!((number.text.as_str(), new.text.as_str()), ("1.", old.text.as_str()));
    // In front of the syllable, on the same line
    assert!(number.x + number.half_width < new.x - new.half_width && number.y == new.y);
    let text = format!("<text>1.\u{a0}{}</text>", old.text);
    assert_eq!(to_musicxml(&page).matches(&text).count(), 1);
    assert_eq!(errors(&truth, &page), errors(&truth, &first));
    by_hand.lyrics = vec![numbered(Some(" "))];
    assert!(recognizer.run(&by_hand).lyrics.iter().all(|s| s.number.is_none()));
}

/// Another text, verse or note for a syllable.
fn syllable(
    page: &Page,
    old: Option<&Syllable>,
    note: usize,
    verse: usize,
    text: &str,
    hyphen: bool,
) -> Change<SyllableAt> {
    let h = &page.heads[note];
    Change {
        at: old.map(|s| (s.x, s.y)),
        new: Some(SyllableAt {
            on: on(&page.staves[h.staff], h.x),
            verse,
            text: text.into(),
            number: old.and_then(|s| Some(s.number.as_ref()?.text.clone())),
            hyphen,
            held: None,
        }),
    }
}

/// The syllables of a verse as "Glo-ri-a".
fn verse(page: &Page, staff: usize, verse: usize) -> Vec<String> {
    let own = page.lyrics.iter().filter(|s| s.staff == staff && s.verse == verse);
    own.map(|s| format!("{}{}", s.text, if s.hyphen { "-" } else { "" }))
        .collect()
}

#[test]
fn lyrics_text_and_hyphens() {
    let (truth, mut recognizer, first) = start("lyrics", "clean");
    let words = verse(&first, 0, 0);
    let own: Vec<&Syllable> = first.lyrics.iter().filter(|s| s.staff == 0 && s.verse == 0).collect();
    let k = (1..own.len()).find(|&k| !own[k - 1].hyphen && !own[k].hyphen).unwrap();

    // The hyphen changes what the next syllable is, too.
    let mut by_hand = Corrections::default();
    let note = own[k].head.unwrap();
    by_hand
        .lyrics
        .push(syllable(&first, Some(own[k]), note, 0, "Söh <&>", true));
    let changed = recognizer.run(&by_hand);
    let mut expected = words.clone();
    expected[k] = "Söh <&>-".into();
    assert_eq!(verse(&changed, 0, 0), expected);
    let new: Vec<&Syllable> = changed.lyrics.iter().filter(|s| s.staff == 0 && s.verse == 0).collect();
    assert_eq!(
        (new[k].syllabic, new[k].score, new[k].manual),
        (Syllabic::Begin, 1.0, true)
    );
    assert_eq!((new[k].x, new[k].y, new[k].head), (own[k].x, own[k].y, own[k].head));
    assert!(matches!(new[k + 1].syllabic, Syllabic::Middle | Syllabic::End));
    let xml = to_musicxml(&changed);
    assert!(xml.contains("<syllabic>begin</syllabic><text>Söh &lt;&amp;&gt;</text>"));
    assert_eq!(errors(&truth, &changed), errors(&truth, &first));

    // Other corrections neither repeat the reading nor change the text.
    let h = first.heads.iter().find(|h| h.staff == 1).unwrap();
    by_hand.notes.push(Change {
        at: Some((h.x, h.y)),
        new: None,
    });
    let both = recognizer.run(&by_hand);
    assert_eq!(verse(&both, 0, 0), expected);
    assert_eq!(both.lyrics.len(), first.lyrics.len());

    // Undoing gives the same as before, and loading stored corrections the same as making them one by one.
    by_hand.notes.clear();
    assert_eq!(to_musicxml(&recognizer.run(&by_hand)), xml);
    assert_eq!(
        to_musicxml(&recognizer.run(&Corrections::default())),
        to_musicxml(&first)
    );
    assert_eq!(to_musicxml(&Recognizer::new(&truth.image).run(&by_hand)), xml);
}

#[test]
fn lyrics_at_other_notes() {
    let (_, mut recognizer, first) = start("lyrics", "clean");
    let xml = to_musicxml(&first);
    let before = lyrics(&xml);
    assert!(first.lyrics.iter().all(Syllable::is_certain));

    // Removing all and typing them again gives the same score.
    let mut by_hand = Corrections::default();
    for s in &first.lyrics {
        by_hand.lyrics.push(Change {
            at: Some((s.x, s.y)),
            new: None,
        });
    }
    let none = recognizer.run(&by_hand);
    assert!(none.lyrics.is_empty() && lyrics(&to_musicxml(&none)).is_empty());
    for s in &first.lyrics {
        let new = syllable(&first, None, s.head.unwrap(), s.verse, &s.text, s.hyphen);
        by_hand.lyrics.push(new);
    }
    let typed = recognizer.run(&by_hand);
    assert_eq!(to_musicxml(&typed), xml);
    assert!(typed.lyrics.iter().all(|s| s.manual && s.added));

    // At another note, the text stays where it is printed, and the one that belonged there makes room.
    let own: Vec<&Syllable> = first.lyrics.iter().filter(|s| s.staff == 0 && s.verse == 0).collect();
    let (s, next) = (own[0], own[1].head.unwrap());
    let mut by_hand = Corrections::default();
    by_hand
        .lyrics
        .push(syllable(&first, Some(s), next, 0, &s.text, s.hyphen));
    let moved = recognizer.run(&by_hand);
    let new = moved.lyrics.iter().find(|n| n.manual).unwrap();
    assert_eq!((new.head, new.x, new.y), (Some(next), s.x, s.y));
    assert_eq!(moved.lyrics.len(), first.lyrics.len());
    assert_eq!(
        moved
            .lyrics
            .iter()
            .filter(|n| n.head == Some(next) && n.verse == 0)
            .count(),
        1
    );

    // It follows this note, and only one syllable of a verse can be set to the same note.
    let h = &first.heads[next];
    let to = (h.x + 12.0, h.step);
    by_hand.notes.push(Change {
        at: Some((h.x, h.y)),
        new: Some(NoteAt {
            on: on(&first.staves[0], to.0),
            step: to.1,
            value: h.value,
            dots: h.dots,
            stem: h.stem,
            beam: h.beam,
            cue: false,
            triplet: false,
            grace: None,
        }),
    });
    let followed = recognizer.run(&by_hand);
    let new = followed.lyrics.iter().find(|n| n.manual).unwrap();
    assert!((followed.heads[new.head.unwrap()].x - to.0).abs() < 0.1);
    by_hand.lyrics.push(syllable(&first, None, next, 0, "other", false));
    let replaced = recognizer.run(&by_hand);
    let manual: Vec<&str> = replaced
        .lyrics
        .iter()
        .filter(|n| n.manual)
        .map(|n| n.text.as_str())
        .collect();
    assert_eq!(manual, ["other"]);

    // Another verse
    let mut by_hand = Corrections::default();
    let verses = 1 + first.lyrics.iter().map(|s| s.verse).max().unwrap();
    by_hand
        .lyrics
        .push(syllable(&first, Some(s), s.head.unwrap(), verses, "Next", false));
    let below = recognizer.run(&by_hand);
    let new = below.lyrics.iter().find(|n| n.manual).unwrap();
    assert!(new.y > s.y + s.half_height && new.head == s.head);
    assert_eq!(lyrics(&to_musicxml(&below)).len(), before.len());
    // An empty text removes the syllable.
    by_hand
        .lyrics
        .push(syllable(&first, Some(new), s.head.unwrap(), verses, " ", false));
    assert_eq!(recognizer.run(&by_hand).lyrics.len(), first.lyrics.len() - 1);
    assert_eq!(to_musicxml(&recognizer.run(&Corrections::default())), xml);
}

#[test]
fn lyrics_on_a_page_without_text() {
    let (truth, mut recognizer, first) = start("melody", "clean");
    assert!(first.lyrics.is_empty());
    let mut by_hand = Corrections::default();
    by_hand.lyrics.push(syllable(&first, None, 0, 0, "Al", true));
    by_hand.lyrics.push(syllable(&first, None, 1, 0, "le", true));
    by_hand.lyrics.push(syllable(&first, None, 2, 0, "lu", false));
    let sung = recognizer.run(&by_hand);
    assert_eq!(verse(&sung, 0, 0), ["Al-", "le-", "lu"]);
    let kinds: Vec<Syllabic> = sung.lyrics.iter().map(|s| s.syllabic).collect();
    assert_eq!(kinds, [Syllabic::Begin, Syllabic::Middle, Syllabic::End]);
    assert_eq!(lyrics(&to_musicxml(&sung)).len(), 3);
    assert_eq!(errors(&truth, &sung), errors(&truth, &first));
}

fn chord(old: Option<&ChordSymbol>, on: (f32, f32), text: &str) -> Change<ChordAt> {
    Change {
        at: old.map(|c| (c.x, c.y)),
        new: Some(ChordAt {
            on,
            place: old.filter(|c| !c.added).map(|c| (c.x, c.y)),
            text: text.into(),
        }),
    }
}

#[test]
fn chord_symbols_by_hand() {
    let (truth, mut recognizer, first) = start("chords", "clean");
    let xml = to_musicxml(&first);
    let before = chord_symbols(&xml);
    assert_eq!(before.len(), first.chords.len());
    let place = |k: usize| on(&first.staves[first.chords[k].staff], chord_places(&first)[k].x);

    // Another text stays at the same time, and signs can be typed with letters.
    let mut by_hand = Corrections::default();
    by_hand.chords.push(chord(Some(&first.chords[2]), place(2), "Bbm7/F#"));
    let changed = recognizer.run(&by_hand);
    let new = &changed.chords[2];
    assert_eq!(new.text, "B♭m7/F♯");
    assert_eq!((new.x, new.y, new.added), (first.chords[2].x, first.chords[2].y, false));
    let after = chord_symbols(&to_musicxml(&changed));
    assert_eq!(
        (&after[2].root, &after[2].bass),
        (&("B".into(), -1), &Some(("F".into(), 1)))
    );
    assert_eq!((after[2].measure, after[2].onset), (before[2].measure, before[2].onset));
    let (missing, extra) = difference(&before, &after);
    assert_eq!((missing.len(), extra.len()), (1, 1));

    // Text that is no chord symbol is kept, but not as a harmony.
    by_hand.chords.push(chord(Some(new), place(2), "N.C. <1>"));
    let other = recognizer.run(&by_hand);
    assert_eq!(other.chords[2].text, "N.C. <1>");
    assert_eq!(confidence(&other).chords[2], 0.0);
    let written = to_musicxml(&other);
    assert!(written.contains("<words>N.C. &lt;1&gt;</words>"));
    assert_eq!(chord_symbols(&written).len(), before.len() - 1);

    // Removed, and added again at the same place
    by_hand.chords.push(Change {
        at: Some((new.x, new.y)),
        new: None,
    });
    let removed = recognizer.run(&by_hand);
    assert_eq!(removed.chords.len(), first.chords.len() - 1);
    assert_eq!(errors(&truth, &removed), errors(&truth, &first));
    by_hand.chords.push(chord(None, place(2), &first.chords[2].text));
    let again = recognizer.run(&by_hand);
    assert!(again.chords[2].added);
    assert_eq!(difference(&before, &chord_symbols(&to_musicxml(&again))).0.len(), 0);

    // An added one can be changed like the others.
    by_hand.chords.push(chord(Some(&again.chords[2]), place(2), "Gsus4"));
    let longer = recognizer.run(&by_hand);
    assert_eq!(
        (longer.chords.len(), longer.chords[2].text.as_str()),
        (first.chords.len(), "Gsus4")
    );
    assert_eq!(chord_places(&longer)[2].onset, chord_places(&first)[2].onset);
    assert_eq!(to_musicxml(&recognizer.run(&Corrections::default())), xml);
}

/// Moved to another note, and typed on a page without any.
#[test]
fn chord_symbols_at_other_notes() {
    let (truth, mut recognizer, first) = start("chords", "clean");
    let places = chord_places(&first);
    let c = &first.chords[0];
    let mut own = first.heads.iter().filter(|h| h.staff == c.staff).collect::<Vec<_>>();
    own.sort_by(|a, b| a.x.total_cmp(&b.x));
    let next = own
        .iter()
        .find(|h| h.x > places[0].x + 2.0 * first.staves[0].spacing_at(h.x))
        .unwrap();
    let mut change = chord(Some(c), on(&first.staves[c.staff], next.x), &c.text);
    change.new.as_mut().unwrap().place = Some((c.x + next.x - places[0].x, c.y));
    let mut by_hand = Corrections::default();
    by_hand.chords.push(change);
    let moved = recognizer.run(&by_hand);
    assert_eq!(moved.chords.len(), first.chords.len());
    let new = moved.chords.iter().position(|c| c.on.is_some()).unwrap();
    assert!(chord_places(&moved)[new].onset > places[0].onset);
    // The notes below it are still there.
    assert_eq!(errors(&truth, &moved), errors(&truth, &first));

    let (_, mut recognizer, first) = start("piano", "clean");
    assert!(first.chords.is_empty());
    let mut by_hand = Corrections::default();
    for (h, text) in first
        .heads
        .iter()
        .filter(|h| h.staff == 0)
        .step_by(3)
        .zip(["Hm", "a7", "B"])
    {
        by_hand.chords.push(chord(None, on(&first.staves[0], h.x), text));
    }
    let typed = recognizer.run(&by_hand);
    assert_eq!(typed.chords.len(), 3);
    let roots: Vec<_> = chord_symbols(&to_musicxml(&typed))
        .iter()
        .map(|c| c.root.clone())
        .collect();
    assert_eq!(roots, [("B".into(), 0), ("A".into(), 0), ("B".into(), -1)]);
}

//! Corrects pages by hand, the way the editor does it, and compares the result with the original score.

use omr_core::corrections::{
    AccidentalAt, Change, ClefAt, Corrections, CurveAt, DynamicAt, HairpinAt, Joint, NoteAt, RestAt, StaffFrame,
    SyllableAt,
};
use omr_core::{
    AccidentalKind, BREATH, BarlineKind, ClefKind, CurveKind, HairpinKind, NoteHead, Page, Recognizer, Staff,
    StemDirection, Syllabic, Syllable, confidence, sounds, to_musicxml,
};
use omr_testkit::score::{curves, difference, lyrics, notes};
use omr_testkit::{CASES, Page as Truth, TruthCurveKind, TruthSign, load};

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
                triplet: false,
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
    let mut wrong = 0;
    for (name, case) in [
        ("trio", "scan"),
        ("trio", "photo"),
        ("piano", "photo"),
        ("rhythm", "scan"),
    ] {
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
        wrong += errors.len();
        assert!(errors.iter().all(|&c| c <= 0.5));
        assert!((doubtful as f32) < 0.12 * sure.len() as f32);
    }
    assert!(wrong > 0, "these pages no longer test anything");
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
fn clef_changes() {
    let truth = page("melody", "clean");
    let mut recognizer = Recognizer::new(&truth.image);
    let first = recognizer.run(&Corrections::default());
    assert!(first.clef_changes.is_empty());
    let staff = &first.staves[0];
    let middle = (staff.x0 + staff.x1) / 2.0;
    let mut by_hand = Corrections::default();
    by_hand.clef_changes.push(Change {
        at: None,
        new: Some(ClefAt {
            on: on(staff, middle),
            kind: ClefKind::F,
            step: 2,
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
    let truth = page("slurs", "clean");
    let mut recognizer = Recognizer::new(&truth.image);
    let first = recognizer.run(&Corrections::default());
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
fn breath_marks() {
    let truth = page("melody", "clean");
    let mut recognizer = Recognizer::new(&truth.image);
    let first = recognizer.run(&Corrections::default());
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

#[test]
fn ties_and_slurs() {
    let truth = page("slurs", "clean");
    let measures = truth.barlines.len() / truth.signature.clefs.len();
    let mut original = curves(&truth.musicxml);
    original.retain(|c| c.to.0 < measures);
    let mut recognizer = Recognizer::new(&truth.image);
    let first = recognizer.run(&Corrections::default());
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
            new: Some(CurveAt { kind, above, from, to }),
        });
    }
    let drawn = recognizer.run(&by_hand);
    assert_eq!(
        difference(&original, &curves(&to_musicxml(&drawn))),
        (Vec::new(), Vec::new())
    );
    assert_eq!(errors(&truth, &drawn), (0, 0));

    // Only correcting what is wrong does as well.
    let mut by_hand = Corrections::default();
    let mut missing = known.clone();
    for c in &first.curves {
        let same = |k: &(bool, usize, usize, Option<bool>)| {
            k.0 == (c.kind == CurveKind::Tie) && near(k.1, c.from) && near(k.2, c.to) && (!k.0 || k.1 == c.from)
        };
        match missing.iter().position(same) {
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
            new: Some(CurveAt { kind, above, from, to }),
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
            hyphen,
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
    let truth = page("lyrics", "clean");
    let mut recognizer = Recognizer::new(&truth.image);
    let first = recognizer.run(&Corrections::default());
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
    let truth = page("lyrics", "clean");
    let mut recognizer = Recognizer::new(&truth.image);
    let first = recognizer.run(&Corrections::default());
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
    let truth = page("melody", "clean");
    let mut recognizer = Recognizer::new(&truth.image);
    let first = recognizer.run(&Corrections::default());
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

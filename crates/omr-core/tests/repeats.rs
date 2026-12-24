//! Endings, signs and words for repeats and key changes that are set by hand on a page without any.

use omr_core::corrections::{Change, EndingAt, JumpAt};
use omr_core::{Corrections, JumpKind, Page, Recognizer, Until, sounds, to_musicxml};
use omr_testkit::load;
use omr_testkit::score::structure;

/// Middle and right end of a measure of the first staff
fn measure(page: &Page, index: usize) -> (f32, f32) {
    let ends: Vec<f32> = page.barlines.iter().filter(|b| b.staff == 0).map(|b| b.x).collect();
    let from = index.checked_sub(1).map_or(page.staves[0].x0, |i| ends[i]);
    ((from + ends[index]) / 2.0, ends[index])
}

fn added(before: &Page, after: &Page) -> Vec<(usize, String)> {
    let old = structure(&to_musicxml(before));
    structure(&to_musicxml(after)).difference(&old).cloned().collect()
}

#[test]
fn by_hand() {
    let truth = load("melody");
    let mut recognizer = Recognizer::new(&truth.image);
    let first = recognizer.run(&Corrections::default());
    assert!(first.endings.is_empty() && first.jumps.is_empty() && first.key_changes.is_empty());
    let staff = first.staves[0].clone();
    let s = staff.spacing_at(staff.x0);
    let on = |x: f32| (x, staff.center_y(x));
    let above = |x: f32| (x, staff.y_at(-2.0, x) - 5.0 * s);

    // A bracket around the second measure whose ends are not quite at the barlines
    let (middle, right) = measure(&first, 1);
    let left = measure(&first, 0).1;
    let mut by_hand = Corrections::default();
    let ending = EndingAt {
        on: on(middle),
        numbers: vec![1, 2],
        from: above(left + 0.5 * s),
        to: above(right - 0.5 * s),
        begins: true,
        closed: true,
    };
    by_hand.endings.push(Change {
        at: None,
        new: Some(ending.clone()),
    });
    let sign = above(measure(&first, 0).0);
    let jump = |kind| JumpAt {
        on: on(sign.0),
        y: sign.1,
        kind,
    };
    by_hand.jumps.push(Change {
        at: None,
        new: Some(jump(JumpKind::Segno)),
    });
    let page = recognizer.run(&by_hand);
    let new = added(&first, &page);
    println!("{new:?}");
    assert_eq!(
        new.iter().filter(|n| n.0 == 1).count(),
        2,
        "start and stop of the ending"
    );
    assert_eq!(new.iter().filter(|n| n.0 == 0).count(), 1, "the sign");
    assert_eq!((page.endings[0].first, page.endings[0].last), (1, 1));
    assert!(page.endings[0].manual && page.jumps[0].manual);
    // The other symbols stay.
    assert_eq!(page.heads.len(), first.heads.len());

    // Others in their places, and none again
    by_hand.jumps.push(Change {
        at: Some(sign),
        new: Some(jump(JumpKind::DalSegno(Until::Fine))),
    });
    let words = recognizer.run(&by_hand);
    assert_eq!(words.jumps.len(), 1);
    assert!(to_musicxml(&words).contains("D.S. al Fine"));
    by_hand.jumps.push(Change {
        at: Some(sign),
        new: None,
    });
    by_hand.endings.push(Change {
        at: Some(page.endings[0].middle()),
        new: None,
    });
    assert_eq!(to_musicxml(&recognizer.run(&by_hand)), to_musicxml(&first));
}

/// Two flats from the second measure on, also in the next line.
#[test]
fn key_changes_by_hand() {
    let truth = load("melody");
    let mut recognizer = Recognizer::new(&truth.image);
    let first = recognizer.run(&Corrections::default());
    let x = measure(&first, 1).0;
    let place = (x, first.staves[0].center_y(x));
    let mut by_hand = Corrections::default();
    by_hand.key_changes.push(Change {
        at: None,
        new: Some((place, -2)),
    });
    let page = recognizer.run(&by_hand);
    let keys = |p: &Page| to_musicxml(p).matches("<fifths>").count();
    assert!(keys(&page) > keys(&first));
    let pitches = |p: &Page| -> Vec<_> { sounds(p).iter().map(|s| (s.pitch, s.alter)).collect() };
    let (before, after) = (pitches(&first), pitches(&page));
    let within = |i: usize| page.heads[i].staff == 0 && page.heads[i].x > measure(&first, 0).1;
    assert!((0..before.len()).any(|i| within(i) && before[i] != after[i]));
    let same = |i: usize| page.heads[i].staff != 0 || within(i) || before[i] == after[i];
    assert!((0..before.len()).all(same));

    let at = &page.key_changes[0];
    by_hand.key_changes.push(Change {
        at: Some((at.x, first.staves[0].center_y(at.x))),
        new: None,
    });
    assert_eq!(to_musicxml(&recognizer.run(&by_hand)), to_musicxml(&first));
}

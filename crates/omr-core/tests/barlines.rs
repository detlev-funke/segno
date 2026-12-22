//! Measures the barlines against the ground truth: each exactly once, with the right kind.

use omr_core::{Barline, BarlineKind, Binarization, BinaryImage, clean_staves, detect_barlines, detect_staves, level};
use omr_testkit::{CASES, Page, TruthBar, TruthBarline, load, load_real};

fn same_kind(t: TruthBar, k: BarlineKind) -> bool {
    matches!(
        (t, k),
        (TruthBar::Single, BarlineKind::Single)
            | (TruthBar::Double, BarlineKind::Double)
            | (TruthBar::Final, BarlineKind::Final)
            | (TruthBar::RepeatStart, BarlineKind::RepeatStart)
            | (TruthBar::RepeatEnd, BarlineKind::RepeatEnd)
    )
}

/// Missing, spurious and misclassified barlines.
fn errors(label: &str, page: &Page) -> usize {
    let gray = level(&page.image, Binarization::Auto);
    let staves = detect_staves(&BinaryImage::from_level(&gray));
    let mut found: Vec<Barline> = detect_barlines(&clean_staves(&gray, &staves));
    let (mut missed, mut wrong): (Vec<&TruthBarline>, Vec<(&TruthBarline, BarlineKind)>) = Default::default();
    for t in &page.barlines {
        let s = staves[t.staff].spacing_at(t.x);
        match found
            .iter()
            .position(|b| b.staff == t.staff && (b.x - t.x).abs() < 0.5 * s)
        {
            Some(i) => {
                let b = found.swap_remove(i);
                if !same_kind(t.kind, b.kind) {
                    wrong.push((t, b.kind));
                }
            }
            None => missed.push(t),
        }
    }
    println!(
        "{label:32} {} barlines: {} missing, {} spurious, {} wrong kind",
        page.barlines.len(),
        missed.len(),
        found.len(),
        wrong.len()
    );
    missed.iter().for_each(|t| println!("   missing  {t:?}"));
    found.iter().for_each(|b| println!("   spurious {b:?}"));
    wrong.iter().for_each(|w| println!("   kind     {w:?}"));
    missed.len() + found.len() + wrong.len()
}

fn check(name: &str) {
    let total: usize = CASES
        .iter()
        .map(|(case, f)| errors(&format!("{name}/{case}"), &f(load(name))))
        .sum();
    assert_eq!(total, 0, "{name}: barline errors");
}

#[test]
fn melody() {
    check("melody");
}

#[test]
fn lyrics() {
    check("lyrics");
}

#[test]
fn piano() {
    check("piano");
}

#[test]
fn ledger() {
    check("ledger");
}

#[test]
fn rhythm() {
    check("rhythm");
}

#[test]
fn real_pages() {
    for (name, page) in load_real() {
        assert_eq!(errors(&name, &page), 0, "{name}: barline errors");
    }
}

//! Compares the chord symbols in the MusicXML output with the original score.

use crate::pages::read;
use omr_core::to_musicxml;
use omr_testkit::parallel::parallel;
use omr_testkit::score::{chord_symbols, difference};
use omr_testkit::{CASES, FIXTURES, load, println};

/// Number of missing or wrong symbols and of wrong or invented ones.
fn measure(name: &str, case: &str) -> (usize, usize) {
    let (label, (page, result)) = (format!("{name}/{case}"), read(name, case));
    let truth = chord_symbols(&page.musicxml);
    let found = chord_symbols(&to_musicxml(&result));
    let (missing, wrong) = difference(&truth, &found);
    println!(
        "{label:24} {:3} symbols: {} missing, {} wrong",
        truth.len(),
        missing.len(),
        wrong.len()
    );
    for (what, all) in [("missing", &missing), ("wrong", &wrong)] {
        for c in all {
            println!(
                "    {what} measure {} at {}: {:?} {} {:?}",
                c.measure, c.onset, c.root, c.ending, c.bass
            );
        }
    }
    (missing.len(), wrong.len())
}

#[test]
fn printed_chord_symbols() {
    let symbols = chord_symbols(&load("chords").musicxml).len();
    let errors = parallel(CASES, |(case, _)| measure("chords", case));
    for (missing, wrong) in &errors {
        assert!(5 * missing <= symbols && 5 * wrong <= symbols);
    }
    let sum: usize = errors.iter().map(|e| e.0).sum();
    assert!(20 * sum <= symbols * errors.len());
}

/// Titles, lyrics, dynamics and notes are no chord symbols.
#[test]
fn nothing_is_invented() {
    let others = FIXTURES.iter().filter(|f| **f != "chords");
    let errors = parallel(others, |f| measure(f, "clean"));
    assert!(errors.iter().all(|e| *e == (0, 0)));
}

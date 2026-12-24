//! Compares the chord symbols in the MusicXML output with the original score.

use omr_core::{recognize, to_musicxml};
use omr_testkit::score::{chord_symbols, difference};
use omr_testkit::{CASES, FIXTURES, Page, load};

/// Number of missing or wrong symbols and of wrong or invented ones.
fn measure(label: &str, page: &Page) -> (usize, usize) {
    let truth = chord_symbols(&page.musicxml);
    let found = chord_symbols(&to_musicxml(&recognize(&page.image)));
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

fn all(pages: Vec<(String, Page)>) -> Vec<(usize, usize)> {
    std::thread::scope(|scope| {
        let run = |(name, page): (String, Page)| scope.spawn(move || measure(&name, &page));
        let all: Vec<_> = pages.into_iter().map(run).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    })
}

#[test]
fn printed_chord_symbols() {
    let page = load("chords");
    let symbols = chord_symbols(&page.musicxml).len();
    let errors = all(CASES
        .iter()
        .map(|(name, distort)| ((*name).into(), distort(page.clone())))
        .collect());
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
    let errors = all(others.map(|f| ((*f).into(), load(f))).collect());
    assert!(errors.iter().all(|e| *e == (0, 0)));
}

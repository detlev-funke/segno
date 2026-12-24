//! Joins the pages of a piece and compares the result with the original score.

use omr_core::{Page, Recognizer, corrections::Corrections, document_to_musicxml, instruments, to_musicxml};
use omr_testkit::load_document;
use omr_testkit::score::{curves, difference, notes, structure};
use std::sync::OnceLock;

fn document() -> &'static (Vec<Page>, String) {
    static DOCUMENT: OnceLock<(Vec<Page>, String)> = OnceLock::new();
    DOCUMENT.get_or_init(|| {
        let (images, score) = load_document();
        let read = |image| Recognizer::new(image).run(&Corrections::default());
        (images.iter().map(read).collect(), score)
    })
}

fn joined() -> String {
    document_to_musicxml(&document().0.iter().collect::<Vec<_>>())
}

/// A part that is not printed in a line rests there.
#[test]
fn notes_of_all_pages() {
    let (truth, found) = (notes(&document().1), notes(&joined()));
    let (lost, extra) = difference(&truth, &found);
    lost.iter().for_each(|n| println!("lost {n:?}"));
    extra.iter().for_each(|n| println!("extra {n:?}"));
    println!("{} of {} notes missing, {} extra", lost.len(), truth.len(), extra.len());
    assert!(lost.len() * 100 <= truth.len() && extra.len() * 100 <= truth.len());
}

/// Also those from the end of a page to the beginning of the next one.
#[test]
fn curves_of_all_pages() {
    let (truth, found) = (curves(&document().1), curves(&joined()));
    let (lost, extra) = difference(&truth, &found);
    lost.iter().for_each(|c| println!("lost {c:?}"));
    extra.iter().for_each(|c| println!("extra {c:?}"));
    println!(
        "{} of {} curves missing, {} extra",
        lost.len(),
        truth.len(),
        extra.len()
    );
    assert!(lost.len() * 20 <= truth.len() && extra.len() * 20 <= truth.len());
    // The first measure of the second page is number 16, counted from 0.
    let over = |all: &[omr_testkit::score::Curve]| all.iter().filter(|c| c.from.0 < 16 && c.to.0 >= 16).count();
    assert!(over(&truth) > 0);
    assert_eq!(over(&truth), over(&found));
}

/// Endings, signs and words for repeats, and changes of the key. One of the endings goes on at the second page.
#[test]
fn order_of_the_measures() {
    let (truth, found) = (structure(&document().1), structure(&joined()));
    truth.difference(&found).for_each(|m| println!("lost {m:?}"));
    found.difference(&truth).for_each(|m| println!("extra {m:?}"));
    assert_eq!(truth, found);
}

#[test]
fn measures_and_parts_go_on() {
    let xml = joined();
    let parts: Vec<&str> = xml.split("<part id=").skip(1).collect();
    assert_eq!(parts.len(), 3);
    for part in &parts {
        for n in 1..=34 {
            assert_eq!(
                part.matches(&format!("<measure number=\"{n}\"")).count(),
                1,
                "measure {n}"
            );
        }
        assert_eq!(part.matches("<measure ").count(), 34);
        assert_eq!(part.matches("<time>").count(), 1);
        assert_eq!(part.matches("new-page=\"yes\"").count(), 1);
        assert_eq!(part.matches("new-system=\"yes\"").count(), 6);
    }
    // F major, D major, F major and C major
    for (part, staves) in parts.iter().zip([1, 1, 2]) {
        assert_eq!(part.matches("<clef").count(), staves);
        assert_eq!(part.matches("<key>").count(), 4);
    }
    let ids: Vec<&str> = xml
        .split(" id=\"")
        .skip(1)
        .filter_map(|t| t.split('"').next())
        .filter(|t| !t.starts_with('P'))
        .collect();
    let mut sorted = ids.clone();
    sorted.sort();
    let twice: Vec<_> = sorted.windows(2).filter(|w| w[0] == w[1]).map(|w| w[0]).collect();
    assert!(twice.is_empty(), "{twice:?}");
}

/// A page alone keeps only the instruments that it needs.
#[test]
fn single_pages() {
    let pages = &document().0;
    assert_eq!(instruments(&pages[0]), 3);
    for page in pages {
        assert_eq!(to_musicxml(page), document_to_musicxml(&[page]));
    }
}

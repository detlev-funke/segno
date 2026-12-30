//! Joins the pages of a piece and compares the result with the original score.

use omr_core::{
    Hairpin, HairpinKind, OctaveLine, Page, PedalLine, Recognizer, TrillLine, corrections::Corrections,
    document_to_musicxml, instruments, to_musicxml,
};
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

/// Place of a line in the lowest staff at the end of a page, or at the beginning
fn place_of_line(page: &Page, at_end: bool) -> (usize, f32, (f32, f32), (f32, f32)) {
    let system = if at_end {
        page.systems.last()
    } else {
        page.systems.first()
    };
    let staff = system.unwrap().staves.end - 1;
    let (lines, s) = (&page.staves[staff], page.staves[staff].spacing_at(0.0));
    let (from, to) = if at_end {
        let bars = page.barlines.iter().filter(|b| b.staff == staff);
        let end = bars.map(|b| b.x).fold(f32::MIN, f32::max);
        (end - 6.0 * s, end)
    } else {
        let notes = page.heads.iter().filter(|h| h.staff == staff);
        let first = notes.map(|h| h.x).fold(f32::MAX, f32::min);
        (first - 2.0 * s, first + 4.0 * s)
    };
    let y = lines.center_y(from) + 5.0 * s;
    (staff, s, (from, y), (to, y))
}

/// Tags of this name and type in the joined pages, with their numbers
fn tags(pages: &[Page], tag: &str, kind: &str) -> Vec<String> {
    let xml = document_to_musicxml(&pages.iter().collect::<Vec<_>>());
    let start = format!("<{tag} type=\"{kind}\"");
    let number = |t: &str| {
        let own = t.split('>').next().unwrap_or_default();
        own.split("number=\"")
            .nth(1)
            .and_then(|n| n.split('"').next())
            .unwrap_or("-")
            .to_owned()
    };
    xml.split(&start).skip(1).map(number).collect()
}

/// A hairpin at the end of a page and one of the same kind at the beginning of the next one are a single one.
#[test]
fn hairpins_go_on_over_the_page() {
    let mut pages = document().0.clone();
    let half = |page: &Page, at_end: bool, kind| {
        let (staff, s, from, to) = place_of_line(page, at_end);
        Hairpin {
            staff,
            kind,
            from,
            to,
            opening: s,
            score: 1.0,
            manual: false,
        }
    };
    let counts = |pages: &[Page]| ["crescendo", "diminuendo", "stop"].map(|kind| tags(pages, "wedge", kind).len());
    pages.iter_mut().for_each(|p| p.dynamics.clear());
    assert_eq!(counts(&pages), [0; 3]);
    let (first, second) = (
        half(&pages[0], true, HairpinKind::Crescendo),
        half(&pages[1], false, HairpinKind::Crescendo),
    );
    pages[0].hairpins.push(first);
    pages[1].hairpins.push(second);
    assert_eq!(counts(&pages), [1, 0, 1]);
    // The systems have different staves, but the number is the same.
    let count = |p: &Page, last: bool| {
        if last { p.systems.last() } else { p.systems.first() }
            .unwrap()
            .staves
            .len()
    };
    assert_ne!(count(&pages[0], true), count(&pages[1], false));
    assert_eq!(tags(&pages, "wedge", "crescendo"), tags(&pages, "wedge", "stop"));
    // Another kind is another hairpin.
    pages[1].hairpins.last_mut().unwrap().kind = HairpinKind::Diminuendo;
    assert_eq!(counts(&pages), [1, 1, 2]);
}

#[test]
fn octave_lines_go_on_over_the_page() {
    let mut pages = document().0.clone();
    for (i, page) in pages.iter_mut().enumerate() {
        let (staff, _, from, to) = place_of_line(page, i == 0);
        page.octaves.push(OctaveLine {
            staff,
            above: false,
            from,
            to,
            score: 1.0,
            manual: false,
        });
    }
    let starts = tags(&pages, "octave-shift", "up");
    assert_eq!((starts.len(), &starts), (1, &tags(&pages, "octave-shift", "stop")));
    // Above the staff, it is another one.
    pages[1].octaves[0].above = true;
    assert_eq!(tags(&pages, "octave-shift", "stop").len(), 2);
}

#[test]
fn pedal_brackets_go_on_over_the_page() {
    let mut pages = document().0.clone();
    for (i, page) in pages.iter_mut().enumerate() {
        let (staff, _, from, to) = place_of_line(page, i == 0);
        page.pedal_lines.push(PedalLine {
            staff,
            from,
            to,
            changes: Vec::new(),
            opens: i == 0,
            closes: i == 1,
            manual: false,
        });
    }
    let counts = |pages: &[Page]| ["start", "stop"].map(|kind| tags(pages, "pedal", kind).len());
    assert_eq!(counts(&pages), [1, 1]);
    // The pedal is released at the end of the page.
    pages[0].pedal_lines[0].closes = true;
    assert_eq!(counts(&pages), [2, 2]);
}

#[test]
fn trill_lines_go_on_over_the_page() {
    let mut pages = document().0.clone();
    for (i, page) in pages.iter_mut().enumerate() {
        let (staff, _, from, to) = place_of_line(page, i == 0);
        let own = (0..page.heads.len()).filter(|&h| page.heads[h].staff == staff && page.heads[h].x > from.0);
        let head = own
            .min_by(|&a, &b| page.heads[a].x.total_cmp(&page.heads[b].x))
            .unwrap();
        page.trill_lines.push(TrillLine {
            staff,
            head,
            from,
            to,
            opens: i == 0,
            closes: true,
            manual: false,
        });
    }
    let counts = |pages: &[Page]| ["start", "stop"].map(|kind| tags(pages, "wavy-line", kind).len());
    assert_eq!(counts(&pages), [1, 1]);
    // It ends long before the end of the page.
    let line = &mut pages[0].trill_lines[0];
    line.to.0 = line.from.0 + 0.4 * (line.to.0 - line.from.0);
    assert_eq!(counts(&pages), [2, 2]);
}

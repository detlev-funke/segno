//! Text around the staves: titles, names, further verses and notices.

use image::GrayImage;
use omr_core::corrections::{Change, TextAt, Titles};
use omr_core::{Corrections, Page, Recognizer, TextKind, TextLine, document_to_musicxml, to_musicxml};

fn sheet() -> GrayImage {
    let path = format!("{}/../../testdata/fixtures/songsheet.png", env!("CARGO_MANIFEST_DIR"));
    image::open(path).unwrap().into_luma8()
}

fn of(page: &Page, kind: TextKind) -> Vec<&str> {
    let own = page.texts.iter().filter(|l| l.kind == kind);
    own.map(|l| l.text.as_str()).collect()
}

#[test]
fn song_sheet() {
    let mut recognizer = Recognizer::new(&sheet());
    let none = Corrections::default();
    let mut page = recognizer.run(&none);
    // The name of the voice is read together with the notes.
    assert_eq!(page.texts.len(), 1);
    assert_eq!(of(&page, TextKind::Name), ["Voice"]);
    let notes = page.heads.len();
    recognizer.read_texts(&mut page, &none);
    assert_eq!(page.heads.len(), notes);
    assert_eq!(of(&page, TextKind::Title), ["The Garden in the Morning"]);
    assert_eq!(of(&page, TextKind::Subtitle), ["An old song of the river"]);
    assert_eq!(of(&page, TextKind::Composer), ["Music: John Miller (1812–1875)"]);
    assert_eq!(of(&page, TextKind::Lyricist), ["Words: Anna Winter"]);
    assert_eq!(
        of(&page, TextKind::Rights),
        ["© 2004 by Garden Music, London. All rights reserved."]
    );
    // Each word has a place of its own: there is only paper between it and the next one, and ink at both of its ends.
    let image = sheet();
    let dark = |(x0, x1): (f32, f32), l: &TextLine| {
        let rows = (l.y - l.half_height) as u32..(l.y + l.half_height) as u32;
        let mut columns = x0.round() as u32..x1.round() as u32;
        columns.any(|x| rows.clone().any(|y| image.get_pixel(x, y).0[0] < 100))
    };
    for l in &page.texts {
        let places = l.places().unwrap_or_else(|| panic!("{}", l.text));
        let ends: Vec<(f32, f32)> = places.iter().map(|p| (p[0] - p[2], p[0] + p[2])).collect();
        for w in ends.windows(2) {
            assert!(
                w[0].1 + 4.0 < w[1].0 && !dark((w[0].1 + 2.0, w[1].0 - 2.0), l),
                "{}",
                l.text
            );
        }
        for (a, b) in ends {
            assert!(dark((a - 1.0, a + 3.0), l) && dark((b - 3.0, b + 1.0), l), "{}", l.text);
        }
        assert!(places.iter().all(|p| (p[1] - l.y).abs() < 3.0), "{}", l.text);
    }
    let verses = page.texts.iter().filter(|l| l.kind == TextKind::Verse);
    let verses: Vec<(Option<u32>, &str)> = verses.map(|l| (l.verse, l.text.as_str())).collect();
    let expected = [
        (Some(2), "2. The morning light is on the hill,"),
        (Some(2), "and all the birds are singing;"),
        (Some(2), "the river and the wind are still,"),
        (Some(2), "and far the bells are ringing."),
        (Some(3), "3. The children come along the road"),
        (Some(3), "with flowers from the meadow,"),
        (Some(3), "and every man puts down his load"),
        (Some(3), "to rest within the shadow."),
    ];
    assert_eq!(verses, expected);
    let xml = to_musicxml(&page);
    for part in [
        "<work-title>The Garden in the Morning</work-title>",
        "<creator type=\"composer\">John Miller (1812–1875)</creator>",
        "<creator type=\"lyricist\">Anna Winter</creator>",
        "<rights>© 2004 by Garden Music, London. All rights reserved.</rights>",
        "<credit-type>subtitle</credit-type><credit-words>An old song of the river</credit-words>",
        "<credit-words>3. The children come along the road\nwith flowers from the meadow,",
    ] {
        assert!(xml.contains(part), "{part}");
    }

    // They stay when the notes are read again, and can be corrected.
    let title = page.texts.iter().find(|l| l.kind == TextKind::Title).unwrap();
    let place = |l: &TextLine| (l.x, l.y);
    let mut by_hand = Corrections::default();
    by_hand.texts.push(Change {
        at: Some(place(title)),
        new: Some(TextAt {
            on: place(title),
            text: "The  Garden & the Morning".into(),
            kind: TextKind::Title,
            verse: None,
        }),
    });
    let subtitle = page.texts.iter().find(|l| l.kind == TextKind::Subtitle).unwrap();
    by_hand.texts.push(Change {
        at: Some(place(subtitle)),
        new: None,
    });
    by_hand.titles = Titles {
        composer: "J. Miller".into(),
        ..Titles::default()
    };
    let next = recognizer.run(&by_hand);
    assert_eq!(next.texts.len(), page.texts.len() - 1);
    assert_eq!(next.titles.title, "The Garden & the Morning");
    assert_eq!(next.titles.lyricist, "Anna Winter");
    let xml = document_to_musicxml(&[&next]);
    assert!(xml.contains("<work-title>The Garden &amp; the Morning</work-title>"));
    assert!(xml.contains("<creator type=\"composer\">J. Miller</creator>"));
    assert!(!xml.contains("old song"));

    // A staff that is changed by hand does not take them away.
    let staff = &page.staves[1];
    let x = (staff.x0 + staff.x1) / 2.0;
    by_hand.staves.push(Change {
        at: Some((x, staff.center_y(x))),
        new: None,
    });
    let changed = recognizer.run(&by_hand);
    assert_eq!(changed.staves.len(), page.staves.len() - 1);
    assert_eq!(changed.texts.len(), next.texts.len());
}

#[test]
fn removed_lyrics_are_no_other_text() {
    let none = Corrections::default();
    let mut recognizer = Recognizer::new(&sheet());
    let mut page = recognizer.run(&none);
    recognizer.read_texts(&mut page, &none);
    // As when a page is opened again whose lyrics and notes were removed
    let mut by_hand = Corrections::default();
    for (x, y) in page.lyrics.iter().map(|l| (l.x, l.y)) {
        let at = Some((x, y));
        by_hand.lyrics.push(Change { at, new: None });
    }
    for (x, y) in page.heads.iter().map(|h| (h.x, h.y)) {
        let at = Some((x, y));
        by_hand.notes.push(Change { at, new: None });
    }
    let mut recognizer = Recognizer::new(&sheet());
    let mut again = recognizer.run(&by_hand);
    recognizer.read_texts(&mut again, &by_hand);
    assert!(again.lyrics.is_empty() && again.heads.is_empty() && !page.lyrics.is_empty());
    let texts = |p: &Page| p.texts.iter().map(|l| l.text.clone()).collect::<Vec<_>>();
    assert_eq!(texts(&again), texts(&page));
}

/// Names of the instruments that are printed in front of the first system
#[test]
fn names_of_the_parts() {
    let path = format!("{}/../../testdata/fixtures/trio.png", env!("CARGO_MANIFEST_DIR"));
    let mut recognizer = Recognizer::new(&image::open(path).unwrap().into_luma8());
    let page = recognizer.run(&Corrections::default());
    assert_eq!(of(&page, TextKind::Name), ["Violin", "Viola", "Cello"]);
    assert_eq!(page.titles.parts, ["Violin", "Viola", "Cello"]);
    assert!(to_musicxml(&page).contains("<part-name>Viola</part-name>"));

    // Corrected and deleted. What was typed for an instrument goes before what is printed, and two lines are two voices.
    let at = |k: usize| (page.texts[k].x, page.texts[k].y);
    let name = |on: (f32, f32), text: &str| TextAt {
        on,
        text: text.into(),
        kind: TextKind::Name,
        verse: None,
    };
    let below = (at(1).0, at(1).1 + 2.5 * page.texts[1].half_height);
    let by_hand = Corrections {
        texts: vec![
            Change {
                at: Some(at(0)),
                new: None,
            },
            Change {
                at: Some(at(1)),
                new: Some(name(at(1), "Viola 1")),
            },
            Change {
                at: None,
                new: Some(name(below, "Viola 2")),
            },
        ],
        titles: Titles {
            parts: vec![String::new(), String::new(), "Bass".into()],
            ..Titles::default()
        },
        ..Corrections::default()
    };
    let next = recognizer.run(&by_hand);
    assert_eq!(next.titles.parts, ["", "Viola 1\nViola 2", "Bass"]);
    let xml = to_musicxml(&next);
    for part in ["Part 1", "Viola 1\nViola 2", "Bass"] {
        assert!(xml.contains(&format!("<part-name>{part}</part-name>")), "{part}");
    }
    assert!(!xml.contains("<credit"));

    // A name that was typed on another page goes first as well.
    let xml = document_to_musicxml(&[&page, &next]);
    for part in ["Violin", "Viola", "Bass"] {
        assert!(xml.contains(&format!("<part-name>{part}</part-name>")), "{part}");
    }
}

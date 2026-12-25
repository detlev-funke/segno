//! Words for tempo and expression that are set by hand on a page without any.

use crate::start;
use omr_core::corrections::{Change, DirectionAt};
use omr_core::{Corrections, Direction, to_musicxml};

#[test]
fn by_hand() {
    let (_, mut recognizer, first) = start("melody", "clean");
    assert!(first.directions.is_empty());
    let staff = first.staves[0].clone();
    let s = staff.spacing_at(staff.x0);
    let bars: Vec<f32> = first.barlines.iter().filter(|b| b.staff == 0).map(|b| b.x).collect();
    // They begin at the first note of the second measure.
    let note = first.heads.iter().filter(|h| h.staff == 0 && h.x > bars[0]);
    let note = note.map(|h| h.x).fold(f32::MAX, f32::min);
    let words = |x: f32, line: f32, text: &str| DirectionAt {
        on: (x, staff.center_y(x)),
        y: staff.y_at(line, x),
        text: text.into(),
        framed: false,
    };
    let mut by_hand = Corrections::default();
    let new = words(note + 3.0 * s, -5.0, "poco  rit. ");
    let place = (new.on.0, new.y);
    by_hand.directions.push(Change {
        at: None,
        new: Some(new),
    });
    let page = recognizer.run(&by_hand);
    assert_eq!(page.directions.len(), 1);
    let found = &page.directions[0];
    assert!(found.manual && found.measure(&page.staves, &page.barlines) == 1);
    // The other symbols stay.
    let xml = to_musicxml(&page);
    let own = "<direction placement=\"above\"><direction-type><words>poco rit.</words></direction-type><staff>1</staff></direction>\n";
    assert_eq!(xml.replace(own, ""), to_musicxml(&first));
    assert_ne!(xml, to_musicxml(&first));
    let measure = xml.split("<measure ").nth(2).unwrap();
    assert!(measure.contains(own) && measure.find("<words>") < measure.find("<note"));

    // Others in their place, below the staff
    by_hand.directions.push(Change {
        at: Some(place),
        new: Some(words(note, 5.0, "slow & soft")),
    });
    let xml = to_musicxml(&recognizer.run(&by_hand));
    assert!(xml.contains("<direction placement=\"below\"><direction-type><words>slow &amp; soft</words>"));
    assert!(!xml.contains("poco rit."));
    // A rehearsal mark in a frame, a little before the barline
    by_hand.directions.push(Change {
        at: Some((note, staff.y_at(5.0, note))),
        new: Some(DirectionAt {
            framed: true,
            ..words(bars[0] - 0.5 * s, -5.0, "B")
        }),
    });
    let page = recognizer.run(&by_hand);
    assert_eq!(page.directions[0].measure(&page.staves, &page.barlines), 1);
    let xml = to_musicxml(&page);
    let own = "<direction placement=\"above\"><direction-type><rehearsal enclosure=\"rectangle\">B</rehearsal></direction-type>";
    assert!(xml.split("<measure ").nth(2).unwrap().contains(own));
    // And none again
    by_hand.directions.push(Change {
        at: Some((bars[0] - 0.5 * s, staff.y_at(-5.0, bars[0]))),
        new: None,
    });
    assert_eq!(to_musicxml(&recognizer.run(&by_hand)), to_musicxml(&first));
}

#[test]
fn measure_without_notes() {
    let (_, _, mut page) = start("piano", "clean");
    page.curves.clear();
    page.articulations.clear();
    // The left hand does not play in the second measure.
    let staff = &page.staves[1];
    let s = staff.spacing_at(staff.x0);
    let bars: Vec<f32> = page.barlines.iter().filter(|b| b.staff == 1).map(|b| b.x).collect();
    let empty = |x: f32| x > bars[0] && x < bars[1];
    page.heads.retain(|h| h.staff != 1 || !empty(h.x));
    page.rests.retain(|r| r.staff != 1 || !empty(r.x));
    let x = (bars[0] + bars[1]) / 2.0;
    page.directions.push(Direction {
        staff: 1,
        text: "♩ = 60".into(),
        x: x + 1.5 * s,
        y: staff.y_at(5.0, x),
        half_width: 2.0 * s,
        half_height: s,
        score: 1.0,
        framed: false,
        manual: true,
    });
    let xml = to_musicxml(&page);
    let measure = xml.split("<measure ").nth(2).unwrap();
    let own = "<direction placement=\"below\"><direction-type><metronome parentheses=\"no\"><beat-unit>quarter</beat-unit>\
               <per-minute>60</per-minute></metronome></direction-type>";
    assert!(measure.contains(own), "{measure}");
}

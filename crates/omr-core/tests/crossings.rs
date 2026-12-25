//! Symbols that touch or cross others, on synthetic pages.

use omr_core::symbols::clean_staves;
use omr_core::{
    AccidentalKind, Binarization, BinaryImage, HeadKind, Known, detect_barlines, detect_heads, detect_staves, level,
    recognize,
};
use omr_testkit::{TruthSign, load};

/// Slurs that cross the end of a barline right above the staff
#[test]
fn slurs_over_barlines() {
    let mut page = load("lyrics");
    // The fourth line, with some space above the staff
    let staff = 3;
    let bars: Vec<f32> = page.barlines.iter().filter(|b| b.staff == staff).map(|b| b.x).collect();
    let lines = &page.staves[staff].lines;
    let (top, s) = (lines[0][0].1, (lines[4][0].1 - lines[0][0].1) / 4.0);
    for x in &bars[..bars.len() - 1] {
        let half = 3.0 * s;
        for dx in -half as i32..=half as i32 {
            let bend = 1.0 - (dx as f32 / half).powi(2);
            let y = top - 0.15 * s - 0.55 * s * bend;
            for dy in 0..(0.1 * s + 0.35 * s * bend).ceil() as i32 {
                page.image
                    .put_pixel((*x as i32 + dx) as u32, (y as i32 + dy) as u32, image::Luma([0]));
            }
        }
    }
    let leveled = level(&page.image, Binarization::Auto);
    let staves = detect_staves(&BinaryImage::from_level(&leveled));
    let found = detect_barlines(&clean_staves(&leveled, &staves));
    let found: Vec<f32> = found.iter().filter(|b| b.staff == staff).map(|b| b.x).collect();
    assert_eq!(found.len(), bars.len(), "{found:?} instead of {bars:?}");
}

/// The stem of a half note and the letter below its head can be taken for a flat of the next staff.
#[test]
fn flats_of_the_next_staff() {
    let page = load("slurs");
    let result = recognize(&page.image);
    let half = |h: &omr_core::NoteHead| h.kind[0].value == HeadKind::Hollow && h.step == -6 && h.staff == 9;
    let halves: Vec<_> = result.heads.iter().filter(|h| half(h)).collect();
    assert!(halves.len() >= 4);
    let flat = result.accidentals.iter().find(|a| a.kind == AccidentalKind::Flat);
    let flat = flat.expect("a flat on this page");
    let mut known = Known::default();
    for h in &halves {
        let mut sign = *flat;
        (sign.staff, sign.step, sign.x, sign.y, sign.score) = (h.staff + 1, 14, h.x, h.y, 0.4);
        known.accidentals.push(sign);
    }
    let leveled = level(&page.image, Binarization::Auto);
    let views = clean_staves(&leveled, &result.staves);
    let found = detect_heads(&views, &known);
    for h in halves {
        assert!(
            found.iter().any(|f| half(f) && (f.x - h.x).abs() < 3.0),
            "the note at {:.0}, {:.0}",
            h.x,
            h.y
        );
    }
}

/// The flag or the stem of the note before can touch the upper end of a natural.
#[test]
fn naturals_below_a_flag() {
    let mut page = load("ledger");
    let naturals: Vec<_> = page
        .accidentals
        .iter()
        .filter(|a| a.kind == TruthSign::Natural)
        .copied()
        .collect();
    assert!(naturals.len() >= 8);
    let lines = &page.staves[0].lines;
    let s = (lines[4][0].1 - lines[0][0].1) / 4.0;
    for a in &naturals {
        let (x, y) = (a.x - 0.32 * s, a.y - 2.2 * s);
        for (dx, dy) in (0..(0.15 * s) as u32).flat_map(|dx| (0..(1.0 * s) as u32).map(move |dy| (dx, dy))) {
            page.image.put_pixel(x as u32 + dx, y as u32 + dy, image::Luma([0]));
        }
    }
    let found = recognize(&page.image).accidentals;
    for t in naturals {
        let same = |a: &omr_core::Accidental| {
            a.kind == AccidentalKind::Natural && a.staff == t.staff && a.step == t.step && (a.x - t.x).abs() < 0.5 * s
        };
        assert!(found.iter().any(same), "the sign at {:.0}, {:.0}", t.x, t.y);
    }
}

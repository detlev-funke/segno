//! Symbols that touch or cross others, on synthetic pages.

use omr_core::symbols::clean_staves;
use omr_core::{
    AccidentalKind, Binarization, BinaryImage, HeadKind, Known, detect_barlines, detect_heads, detect_staves, level,
    recognize,
};
use omr_testkit::load;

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

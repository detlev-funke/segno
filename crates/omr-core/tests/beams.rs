//! Groups of notes under a beam, on synthetic pages.

use image::Luma;
use omr_core::symbols::clean_staves;
use omr_core::{Binarization, NoteHead, StemDirection, join_beams, level, recognize, to_musicxml};
use omr_testkit::{CASES, FIXTURES, load, parallel::parallel};

/// Number of chords in each group of notes and of grace notes, for each measure. The order of the voices does not matter.
fn groups(musicxml: &str) -> Vec<Vec<usize>> {
    let measures = musicxml.split("<measure ").skip(1).map(groups_in_measure);
    measures.collect()
}

fn groups_in_measure(musicxml: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for small in [false, true] {
        let mut open = false;
        for note in musicxml.split("<note").skip(1) {
            let note = note.split("</note>").next().expect("text before the end");
            let tag = note.split("<beam number=\"1\">").nth(1);
            let (Some(tag), true) = (tag, note.contains("<grace") == small && !note.contains("<chord/>")) else {
                continue;
            };
            assert_eq!(tag.starts_with("begin"), !open, "every beam ends: {note}");
            open = !tag.starts_with("end");
            if tag.starts_with("begin") {
                out.push(0);
            }
            *out.last_mut().expect("a beam has begun") += 1;
        }
    }
    out.sort_unstable();
    out
}

#[test]
fn groups_of_notes() {
    let (_, distort) = CASES.iter().find(|c| c.0 == "photo").expect("known case");
    parallel(FIXTURES, |fixture| {
        let page = distort(load(fixture));
        let found = groups(&to_musicxml(&recognize(&page.image)));
        // The score can go on after the page.
        let mut expected = groups(&page.musicxml);
        expected.truncate(found.len());
        assert!(found.len() >= 20, "{fixture}: {} measures", found.len());
        assert_eq!(found, expected, "{fixture}");
    });
}

/// The gap makes them look like flags, but the ink goes on from stem to stem.
#[test]
fn beams_on_broken_stems() {
    for fixture in ["melody", "rhythm"] {
        let page = load(fixture);
        let lines = &page.staves[0].lines;
        let s = (lines[4][0].1 - lines[0][0].1) / 4.0;
        let whole = recognize(&page.image).heads;
        let mut image = page.image.clone();
        for (k, h) in whole.iter().enumerate() {
            let before = |o: &NoteHead| o.beam && o.staff == h.staff && h.x - o.x < 7.0 * s;
            let (true, Some((x, end)), Some(stem)) = (h.beam, h.stem_end, h.stem) else {
                continue;
            };
            if whole[..k].iter().any(before) {
                continue;
            }
            let down = if stem == StemDirection::Up { 1.0 } else { -1.0 };
            for d in (0.3 * s) as i32..(0.8 * s) as i32 {
                for x in (x - 0.15 * s) as u32..=(x + 0.15 * s) as u32 {
                    image.put_pixel(x, (end + down * d as f32) as u32, Luma([255]));
                }
            }
        }
        let result = recognize(&image);
        let mut heads = result.heads.clone();
        // Here, the check of the measures is not what is tested.
        let same = |a: &NoteHead, b: &NoteHead| (a.x - b.x).abs() < 0.2 * s && (a.y - b.y).abs() < 0.2 * s;
        for h in &mut heads {
            h.value = whole.iter().find(|w| same(w, h)).map_or(h.value, |w| w.value);
            h.beam = false;
        }
        let views = clean_staves(&level(&image, Binarization::Auto), &result.staves);
        join_beams(&views, &result.barlines, false, &mut heads);
        for h in &heads {
            let expected = whole.iter().find(|w| same(w, h)).is_some_and(|w| w.beam);
            assert_eq!(h.beam, expected, "{fixture}: the note at {:.0}, {:.0}", h.x, h.y);
        }
    }
}

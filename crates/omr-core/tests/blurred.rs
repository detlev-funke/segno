//! Signs that small or blurred photos leave only a part of, on synthetic pages.

use image::{GrayImage, Luma, imageops};
use omr_core::{BREATH, recognize};
use omr_testkit::{HARDER, Page, load};

fn distorted(fixture: &str, case: &str) -> Page {
    let (_, distort) = HARDER.iter().find(|c| c.0 == case).expect("known case");
    distort(load(fixture))
}

/// Blurs a part of the picture until its lines are only a little darker than the paper around them.
fn blur(image: &mut GrayImage, (x, y): (f32, f32), (w, h): (f32, f32), sigma: f32, strength: f32) {
    let (x0, y0) = ((x - w / 2.0) as u32, (y - h / 2.0) as u32);
    let part = imageops::crop_imm(image, x0, y0, w as u32, h as u32).to_image();
    let mut part = imageops::blur(&part, sigma);
    for p in part.pixels_mut() {
        *p = Luma([255 - ((255 - p[0]) as f32 * strength) as u8]);
    }
    imageops::replace(image, &part, x0 as i64, y0 as i64);
}

fn near(a: (f32, f32), b: (f32, f32), reach: f32) -> bool {
    (a.0 - b.0).abs() < reach && (a.1 - b.1).abs() < reach
}

/// The key of the first staff and the places of its signs, from left to right.
fn key_signs(result: &omr_core::Page) -> Vec<(f32, f32)> {
    let first = result.heads.iter().filter(|h| h.staff == 0).map(|h| h.x);
    let first = first.fold(f32::MAX, f32::min);
    let own = result.accidentals.iter().filter(|a| a.staff == 0 && a.x < first);
    let mut own: Vec<(f32, f32)> = own.map(|a| (a.x, a.y)).collect();
    own.sort_by(|a, b| a.0.total_cmp(&b.0));
    own
}

#[test]
fn blurred_sign_of_a_key() {
    let page = load("lyrics");
    // One line alone, so that no other one tells where the signs are.
    let lines = &page.staves[0].lines;
    let s = (lines[4][0].1 - lines[0][0].1) / 4.0;
    let height = (lines[4][0].1 + 5.0 * s) as u32;
    let image = imageops::crop_imm(&page.image, 0, 0, page.image.width(), height).to_image();
    let signs = key_signs(&recognize(&image));
    assert_eq!(signs.len(), 3);
    for (n, strength) in [(0, 0.6), (1, 0.8)] {
        let mut image = image.clone();
        blur(&mut image, signs[n], (0.9 * s, 2.6 * s), 0.25 * s, strength);
        let found = key_signs(&recognize(&image));
        assert_eq!(found.len(), 3, "sign {n}: {found:?} instead of {signs:?}");
        assert!(
            near(found[n], signs[n], 0.4 * s),
            "sign {n}: {found:?} instead of {signs:?}"
        );
    }
}

/// Some symbols are blurred and a bit larger than the others.
#[test]
fn blurred_chord_symbols() {
    const LARGER: f32 = 1.12;
    let page = load("chords");
    let lines = &page.staves[0].lines;
    let s = (lines[4][0].1 - lines[0][0].1) / 4.0;
    let clear = recognize(&page.image).chords;
    let mut image = page.image.clone();
    let chosen: Vec<_> = clear.iter().skip(1).step_by(5).collect();
    for c in &chosen {
        let (w, h) = (2.0 * c.half_width + 0.3 * s, 2.0 * c.half_height + 0.3 * s);
        let (x0, y0) = (c.x - w / 2.0, c.y - h / 2.0);
        let part = imageops::crop_imm(&image, x0 as u32, y0 as u32, w as u32, h as u32).to_image();
        let (width, height) = ((w * LARGER) as u32, (h * LARGER) as u32);
        let part = imageops::resize(&part, width, height, imageops::FilterType::Triangle);
        let part = imageops::blur(&part, 0.1 * s);
        // The baseline stays where it is.
        imageops::replace(&mut image, &part, x0 as i64, (y0 + h - h * LARGER) as i64);
    }
    let found = recognize(&image).chords;
    let own = |c: &&&omr_core::ChordSymbol| {
        found
            .iter()
            .any(|f| near((f.x, f.y), (c.x, c.y), s) && f.text == c.text)
    };
    let count = chosen.iter().filter(own).count();
    assert!(count as f32 >= 0.7 * chosen.len() as f32, "{count} of {}", chosen.len());
}

/// Of the breath marks, only the dark part with the start of the tail is left.
#[test]
fn breath_marks_in_small_photos() {
    let page = distorted("melody", "bad-messenger");
    let found = recognize(&page.image).dynamics;
    let truth = page.dynamics.iter().filter(|d| d.mark == BREATH);
    let missing: Vec<_> = truth
        .filter(|t| {
            !found
                .iter()
                .any(|f| f.mark == BREATH && near((f.x, f.y), (t.x, t.y), 8.0))
        })
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
    let spurious = found.iter().find(|f| {
        !page
            .dynamics
            .iter()
            .any(|t| f.mark == t.mark && near((f.x, f.y), (t.x, t.y), 12.0))
    });
    assert!(spurious.is_none(), "{spurious:?}");
}

/// One of the marks touches the lowest line, and with it the note.
#[test]
fn dynamics_in_small_photos() {
    let page = distorted("melody", "messenger");
    let found = recognize(&page.image).dynamics;
    let is_found = |mark: &str, at: (f32, f32)| found.iter().any(|f| f.mark == mark && near((f.x, f.y), at, 12.0));
    let missing: Vec<_> = page
        .dynamics
        .iter()
        .filter(|t| !is_found(&t.mark, (t.x, t.y)))
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
    // Two heads high above the staff look like letters.
    let marks = recognize(&distorted("ledger", "messenger").image).dynamics;
    assert!(marks.is_empty(), "{marks:?}");
}

/// Strokes through their stems, short beams and heads of nearly the usual size
#[test]
fn grace_notes_in_small_photos() {
    let page = distorted("graces", "messenger");
    let found = recognize(&page.image).heads;
    let truth: Vec<_> = page.heads.iter().filter(|t| t.grace.is_some()).collect();
    let is_found = |t: &&&omr_testkit::TruthHead| {
        found
            .iter()
            .any(|h| h.grace.is_some() && h.value == t.value && h.step == t.step && near((h.x, h.y), (t.x, t.y), 5.0))
    };
    let count = truth.iter().filter(is_found).count();
    let spurious = found.iter().filter(|h| h.grace.is_some()).count() - count;
    println!("{count} of {} grace notes, {spurious} others", truth.len());
    assert!(count as f32 >= 0.92 * truth.len() as f32);
    assert_eq!(spurious, 0);
}

/// The f reaches into the staff from above. Without that part, it looks like a p.
#[test]
fn dynamics_that_reach_into_the_staff() {
    for (spacing, sigma) in [(11.5, 1.2), (9.0, 0.8)] {
        let page = load("melody");
        let lines = &page.staves[0].lines;
        let k = 4.0 * spacing / (lines[4][0].1 - lines[0][0].1);
        let size = |a: u32| (a as f32 * k) as u32;
        let (width, height) = (size(page.image.width()), size(page.image.height()));
        let clear = imageops::resize(&page.image, width, height, imageops::FilterType::Triangle);
        let clear = imageops::blur(&clear, sigma);
        let mark = page.dynamics.iter().find(|d| d.mark == "mf").expect("an mf");
        let (w, h) = ((3.4 * spacing) as u32, (2.6 * spacing) as u32);
        let corner = ((mark.x * k) as u32 - w / 2, (mark.y * k) as u32 - h / 2);
        let part = imageops::crop_imm(&clear, corner.0, corner.1, w, h).to_image();
        let has_ink = |y: &u32| (0..w).any(|x| part.get_pixel(x, *y)[0] < 128);
        let end = (0..h).filter(has_ink).max().expect("ink");

        // Copies of the mark wherever there is paper above a staff, each a bit deeper than the one before.
        let mut image = clear.clone();
        let mut places = Vec::new();
        for staff in &page.staves {
            let line = &staff.lines[0];
            let top = line[0].1 * k;
            let mut x = line[0].0 * k + 8.0 * spacing;
            while x < line[line.len() - 1].0 * k - 3.0 * spacing {
                let depth = (places.len() % 7) as f32 * 0.1;
                let (x0, y0) = (x as u32 - w / 2, (top + depth * spacing) as u32 - end);
                let free = |y: u32| (x0..x0 + w).all(|x| clear.get_pixel(x, y)[0] > 150);
                if (y0..(top - 0.3 * spacing) as u32).all(free) {
                    for (i, j, p) in part.enumerate_pixels() {
                        let old = image.get_pixel_mut(x0 + i, y0 + j);
                        old[0] = old[0].min(p[0]);
                    }
                    places.push((x, (y0 + h / 2) as f32, depth));
                }
                x += 1.6 * w as f32;
            }
        }
        let found = recognize(&image).dynamics;
        let read = |p: &(f32, f32, f32)| found.iter().find(|f| near((f.x, f.y), (p.0, p.1), spacing));
        let wrong: Vec<_> = places.iter().filter_map(read).filter(|f| f.mark != "mf").collect();
        assert!(wrong.is_empty(), "{wrong:?}");
        let shallow: Vec<_> = places.iter().filter(|p| p.2 < 0.25).collect();
        let count = shallow.iter().filter(|p| read(p).is_some()).count();
        println!("{count} of {} marks", shallow.len());
        assert!(count as f32 >= 0.8 * shallow.len() as f32);
    }
}

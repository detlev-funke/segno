//! Finds the pages on photos of a double page, in every direction.

use image::imageops::{FilterType, replace, resize, rotate90, rotate180, rotate270};
use image::{GrayImage, Luma};
use omr_core::{cut_pages, find_sheets, recognize};
use omr_testkit::load_document;

type Page = [(f32, f32); 4];

fn assert_near(found: &[Page], wanted: &[Page]) {
    assert_eq!(found.len(), wanted.len(), "{found:?}");
    for (f, w) in found.iter().flatten().zip(wanted.iter().flatten()) {
        assert!((f.0 - w.0).hypot(f.1 - w.1) < 14.0, "{found:?} instead of {wanted:?}");
    }
}

/// Both pages of the duet on a table, in half of their size
fn book() -> GrayImage {
    let mut table = GrayImage::from_pixel(3700, 2800, Luma([90]));
    for (page, x) in load_document().0.iter().zip([190, 1844]) {
        replace(&mut table, page, x, 230);
    }
    table
}

#[test]
fn pages_of_a_photo_on_its_side_are_upright_and_in_order() {
    let small = resize(&book(), 1850, 1400, FilterType::Triangle);
    let corners = |[l, t, r, b]: [f32; 4]| [(l, t), (r, t), (r, b), (l, b)];
    let upright = find_sheets(&small).pages;
    let wanted = [corners([95., 115., 922., 1284.]), corners([922., 115., 1749., 1284.])];
    assert_near(&upright, &wanted);
    // The first corner stays the top left one of the page that is read first.
    let right = wanted.map(|page| page.map(|(x, y)| (1400.0 - y, x)));
    let left = wanted.map(|page| page.map(|(x, y)| (y, 1850.0 - x)));
    assert_near(&find_sheets(&rotate90(&small)).pages, &right);
    assert_near(&find_sheets(&rotate270(&small)).pages, &left);
}

#[test]
fn an_image_on_its_side_that_is_filled_by_its_page_is_not_cut() {
    let page = &load_document().0[0];
    for turned in [rotate90(page), rotate180(page), rotate270(page)] {
        assert_eq!(cut_pages(&turned, true).len(), 1);
        assert!(find_sheets(&turned).pages.is_empty());
    }
}

#[test]
fn both_pages_are_read_like_their_scans() {
    let read: Vec<_> = cut_pages(&rotate90(&book()), true).iter().map(recognize).collect();
    assert_eq!(read.len(), 2);
    for (page, scan) in read.iter().zip(load_document().0) {
        let scan = recognize(&scan);
        assert_eq!(page.staves.len(), scan.staves.len());
        let (found, wanted) = (page.heads.len() as f32, scan.heads.len() as f32);
        assert!(
            (found - wanted).abs() <= 0.02 * wanted,
            "{found} heads instead of {wanted}"
        );
    }
}

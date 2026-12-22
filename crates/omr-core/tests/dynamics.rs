//! Measures the dynamics against the ground truth.

use omr_core::{Binarization, BinaryImage, clean_staves, detect_dynamics, detect_staves, level};
use omr_testkit::{CASES, Page, load, load_real};

/// Missing and spurious marks; a wrong mark counts as both.
fn errors(label: &str, page: &Page) -> usize {
    let gray = level(&page.image, Binarization::Auto);
    let staves = detect_staves(&BinaryImage::from_level(&gray));
    let views = clean_staves(&gray, &staves);
    let start = std::time::Instant::now();
    let mut found = detect_dynamics(&views);
    let ms = start.elapsed().as_millis();
    let s = staves[0].spacing_at(page.image.width() as f32 / 2.0);
    let reach = if page.exact { (0.8, 0.8) } else { (4.5, 12.0) };
    let mut missed = Vec::new();
    for t in &page.dynamics {
        let near = |x: f32, y: f32| (x - t.x).abs() < reach.0 * s && (y - t.y).abs() < reach.1 * s;
        match found.iter().position(|d| d.mark == t.mark && near(d.x, d.y)) {
            Some(i) => drop(found.swap_remove(i)),
            None => missed.push(t),
        }
    }
    println!(
        "{label:32} {} dynamics: {} missing, {} spurious  {ms} ms",
        page.dynamics.len(),
        missed.len(),
        found.len()
    );
    missed.iter().for_each(|t| println!("   missing  {t:?}"));
    found.iter().for_each(|d| println!("   spurious {d:?}"));
    missed.len() + found.len()
}

fn check(name: &str) {
    let total: usize = CASES
        .iter()
        .map(|(case, f)| errors(&format!("{name}/{case}"), &f(load(name))))
        .sum();
    assert_eq!(total, 0, "{name}: wrong dynamics");
}

#[test]
fn melody() {
    check("melody");
}

#[test]
fn lyrics() {
    check("lyrics");
}

#[test]
fn piano() {
    check("piano");
}

#[test]
fn ledger() {
    check("ledger");
}

#[test]
fn rhythm() {
    check("rhythm");
}

#[test]
fn real_pages() {
    for (name, page) in load_real() {
        assert_eq!(errors(&name, &page), 0, "{name}: wrong dynamics");
    }
}

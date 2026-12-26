//! Measures staff detection against the ground truth, on clean and distorted pages.

use omr_core::{Binarization, DewarpOptions, Staff, Verticals, binarize, detect_staves, dewarp};
use omr_testkit::parallel::parallel;
use omr_testkit::{CASES, FIXTURES, Page, TruthStaff, load, load_real, println};

struct Report {
    /// Mean and 99th percentile error in staff spacings.
    mean: f32,
    p99: f32,
    /// Largest deviation of the staff ends in staff spacings.
    ends: f32,
}

fn detect(page: &Page) -> Vec<Staff> {
    detect_staves(&binarize(&page.image, Binarization::Auto))
}

fn truth_spacing(t: &TruthStaff) -> f32 {
    let i = t.lines[0].len() / 2;
    (t.lines[4][i].1 - t.lines[0][i].1) / 4.0
}

/// Requires exactly the true staves (none missing, none invented) and measures the deviation.
fn compare(label: &str, page: &Page) -> Report {
    let found = detect(page);
    let mut errors = Vec::new();
    let mut ends = 0.0f32;
    assert_eq!(found.len(), page.staves.len(), "{label}: number of staves");
    for truth in &page.staves {
        let s = truth_spacing(truth);
        let mid = truth.lines[2][truth.lines[2].len() / 2];
        let staff = found
            .iter()
            .min_by(|a, b| {
                (a.center_y(mid.0) - mid.1)
                    .abs()
                    .total_cmp(&(b.center_y(mid.0) - mid.1).abs())
            })
            .unwrap();
        for (k, line) in truth.lines.iter().enumerate() {
            errors.extend(line.iter().map(|p| (staff.lines[k].y_at(p.0) - p.1).abs() / s));
        }
        let (l, r) = (truth.lines[2][0].0, truth.lines[2].last().unwrap().0);
        ends = ends.max((staff.x0 - l).abs() / s).max((staff.x1 - r).abs() / s);
    }
    errors.sort_by(f32::total_cmp);
    let report = Report {
        mean: errors.iter().sum::<f32>() / errors.len() as f32,
        p99: errors[errors.len() * 99 / 100],
        ends,
    };
    println!(
        "{label:32} mean {:.3}  p99 {:.3}  ends {:.2}",
        report.mean, report.p99, report.ends
    );
    report
}

/// An error of 0.25 staff spacings could move a note to the neighboring step.
fn check(name: &str) {
    let failures = parallel(CASES, |(case, distort)| {
        let label = format!("{name}/{case}");
        let r = compare(&label, &distort(load(name)));
        (r.mean >= 0.05 || r.p99 >= 0.15 || r.ends >= 0.3).then_some(label)
    });
    let failures: Vec<String> = failures.into_iter().flatten().collect();
    assert!(failures.is_empty(), "not accurate enough: {failures:?}");
}

// One test per page, so that they run in parallel.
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

/// After straightening, the lines have to be exactly horizontal at their nominal positions.
#[test]
fn dewarped_lines_are_straight() {
    /// The lines of small staves are thin and therefore pale.
    const MAX_GRAY: u8 = 200;
    parallel(FIXTURES, |name| {
        let page = load(name).curl(40.0).rotate(2.0);
        let staves = detect(&page);
        let verticals = Verticals::estimate(&binarize(&page.image, Binarization::Auto), &staves);
        for staff in staves {
            let img = dewarp(&page.image, &staff, &verticals, &DewarpOptions::default());
            let (w, h) = img.image.dimensions();
            assert_eq!(h, 320);
            let margin = 25;
            for k in 0..5 {
                let y = img.line_y(k) as u32;
                let dark = (margin..w - margin)
                    .filter(|&x| (y - 2..=y + 1).any(|y| img.image.get_pixel(x, y)[0] < MAX_GRAY))
                    .count();
                let share = dark as f32 / (w - 2 * margin) as f32;
                assert!(share > 0.97, "{name}, line {k}: only {share:.2} covered");
            }
            // Inverse mapping: a point on line 0 lands on the detected line of the page.
            let (x, y) = img.to_page(w as f32 / 2.0, img.line_y(0));
            assert!((staff.lines[0].y_at(x) - y).abs() < 0.1);
        }
    });
}

/// Verified real pages: the same staves, lines shifted only minimally at most.
#[test]
fn real_pages() {
    for (name, page) in load_real() {
        let r = compare(&name, &page);
        assert!(r.mean < 0.03 && r.p99 < 0.1 && r.ends < 0.3, "{name}: lines deviate");
    }
}

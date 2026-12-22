//! Misst die Linienerkennung gegen Ground Truth, auf sauberen und verzerrten Seiten.

use omr_core::{Binarization, DewarpOptions, Staff, binarize, detect_staves, dewarp};
use omr_testkit::{CASES, FIXTURES, Page, TruthStaff, load};

struct Report {
    /// Mittlerer / 99-Perzentil-Fehler in Linienabständen.
    mean: f32,
    p99: f32,
    /// Größte Abweichung der Systemenden in Linienabständen.
    ends: f32,
}

fn detect(page: &Page) -> Vec<Staff> {
    detect_staves(&binarize(&page.image, Binarization::Auto))
}

fn truth_spacing(t: &TruthStaff) -> f32 {
    let i = t.lines[0].len() / 2;
    (t.lines[4][i].1 - t.lines[0][i].1) / 4.0
}

/// Verlangt genau die wahren Systeme (keine fehlenden, keine erfundenen) und misst die Abweichung.
fn compare(label: &str, page: &Page) -> Report {
    let found = detect(page);
    let mut errors = Vec::new();
    let mut ends = 0.0f32;
    assert_eq!(found.len(), page.staves.len(), "{label}: Anzahl der Systeme");
    for truth in &page.staves {
        let s = truth_spacing(truth);
        let mid = truth.lines[2][truth.lines[2].len() / 2];
        let staff = found
            .iter()
            .min_by(|a, b| (a.center_y(mid.0) - mid.1).abs().total_cmp(&(b.center_y(mid.0) - mid.1).abs()))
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
    println!("{label:32} mean {:.3}  p99 {:.3}  Enden {:.2}", report.mean, report.p99, report.ends);
    report
}

/// Ein Fehler von 0,25 Linienabständen könnte eine Note auf die Nachbarstufe schieben.
fn check(name: &str) {
    let mut failures = Vec::new();
    for (case, distort) in CASES {
        let label = format!("{name}/{case}");
        let r = compare(&label, &distort(load(name)));
        if r.mean >= 0.05 || r.p99 >= 0.15 || r.ends >= 0.3 {
            failures.push(label);
        }
    }
    assert!(failures.is_empty(), "zu ungenau: {failures:?}");
}

// Je Seite ein Test, damit sie parallel laufen.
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

/// Nach dem Geraderechnen müssen die Linien exakt waagerecht an den Sollpositionen liegen.
#[test]
fn dewarped_lines_are_straight() {
    for name in FIXTURES {
        let page = load(name).curl(40.0).rotate(2.0);
        for staff in detect(&page) {
            let img = dewarp(&page.image, &staff, &DewarpOptions::default());
            let (w, h) = img.image.dimensions();
            assert_eq!(h, 320);
            let margin = 25;
            for k in 0..5 {
                let y = img.line_y(k) as u32;
                let dark = (margin..w - margin)
                    .filter(|&x| (y - 2..=y + 1).any(|y| img.image.get_pixel(x, y)[0] < 150))
                    .count();
                let share = dark as f32 / (w - 2 * margin) as f32;
                assert!(share > 0.97, "{name}, Linie {k}: nur {share:.2} belegt");
            }
            // Rückabbildung: Punkt auf Linie 0 landet auf der erkannten Linie der Seite.
            let (x, y) = img.to_page(w as f32 / 2.0, img.line_y(0));
            assert!((staff.lines[0].y_at(x) - y).abs() < 0.1);
        }
    }
}

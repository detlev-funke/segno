//! Measures notehead detection against the ground truth.

use omr_core::{
    Binarization, BinaryImage, HeadKind, NoteHead, clean_staves, detect_barlines, detect_heads, detect_staves, level,
};
use omr_testkit::{CASES, Page, TruthHead, TruthKind, load, load_real};

#[derive(Default)]
struct Score {
    truth: usize,
    found: usize,
    /// Head in the right place with the right step.
    correct: usize,
    /// Of these, filled/half/whole is right too.
    kind: usize,
}

impl Score {
    fn recall(&self) -> f32 {
        self.correct as f32 / self.truth as f32
    }
    fn precision(&self) -> f32 {
        self.correct as f32 / self.found.max(1) as f32
    }
    fn kinds(&self) -> f32 {
        self.kind as f32 / self.correct.max(1) as f32
    }
}

fn same_kind(t: TruthKind, k: HeadKind) -> bool {
    matches!(
        (t, k),
        (TruthKind::Filled, HeadKind::Filled)
            | (TruthKind::Hollow, HeadKind::Hollow)
            | (TruthKind::Whole, HeadKind::Whole)
    )
}

fn evaluate(label: &str, page: &Page) -> Score {
    let start = std::time::Instant::now();
    let gray = level(&page.image, Binarization::Auto);
    let staves = detect_staves(&BinaryImage::from_level(&gray));
    let t1 = start.elapsed();
    let views = clean_staves(&gray, &staves);
    let barlines = detect_barlines(&views);
    let mut found: Vec<NoteHead> = detect_heads(&views, &barlines);
    let t2 = start.elapsed();
    let mut score = Score {
        truth: page.heads.len(),
        found: found.len(),
        ..Score::default()
    };
    let mut missed: Vec<&TruthHead> = Vec::new();
    let mut wrong_kind = Vec::new();
    for t in &page.heads {
        let s = staves[t.staff].spacing_at(t.x);
        let hit = found
            .iter()
            .enumerate()
            .filter(|(_, h)| h.staff == t.staff && h.step == t.step && (h.x - t.x).abs() < 0.6 * s)
            .min_by(|a, b| (a.1.x - t.x).abs().total_cmp(&(b.1.x - t.x).abs()))
            .map(|(i, _)| i);
        match hit {
            Some(i) => {
                let h = found.swap_remove(i);
                score.correct += 1;
                if same_kind(t.kind, h.kind[0].value) {
                    score.kind += 1;
                } else {
                    wrong_kind.push(*t);
                }
            }
            None => missed.push(t),
        }
    }
    println!(
        "{label:32} recall {:.3}  precision {:.3}  kind {:.3}   ({} missing, {} spurious, {} wrong kind)  {} + {} ms",
        score.recall(),
        score.precision(),
        score.kinds(),
        missed.len(),
        found.len(),
        wrong_kind.len(),
        t1.as_millis(),
        (t2 - t1).as_millis(),
    );
    if std::env::var_os("OMR_VERBOSE").is_some() {
        missed.iter().for_each(|t| println!("   missing  {t:?}"));
        found.iter().for_each(|h| println!("   spurious {h:?}"));
        wrong_kind.iter().for_each(|t| println!("   kind     {t:?}"));
    }
    score
}

/// Dense chords in degraded images still lose too many heads. Raise these limits as detection improves.
const KNOWN_WEAK: [(&str, f32); 2] = [("piano/scan", 0.94), ("piano/photo", 0.945)];

fn check(name: &str) {
    let mut failures = Vec::new();
    for (case, distort) in CASES {
        let label = format!("{name}/{case}");
        let r = evaluate(&label, &distort(load(name)));
        let min_recall = KNOWN_WEAK.iter().find(|w| w.0 == label).map_or(0.97, |w| w.1);
        if r.recall() < min_recall || r.precision() < 0.97 || r.kinds() < 0.97 {
            failures.push(label);
        }
    }
    assert!(failures.is_empty(), "not accurate enough: {failures:?}");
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
fn real_pages() {
    let pages = load_real();
    if pages.is_empty() {
        println!("testdata/private is missing, skipping real pages");
    }
    for (name, page) in pages {
        let r = evaluate(&name, &page);
        assert!(
            r.recall() >= 0.95 && r.precision() >= 0.95 && r.kinds() >= 0.95,
            "{name}: not accurate enough"
        );
    }
}

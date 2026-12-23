//! Compares the lyrics in the MusicXML output with the original score.

use omr_core::{recognize, to_musicxml};
use omr_testkit::score::{Lyric, lyrics};
use omr_testkit::{CASES, Page, load, load_drafts, load_real};
use std::collections::{BTreeMap, BTreeSet};

struct Score {
    /// Share of the letters that are wrong, missing or invented.
    letters: f32,
    /// The same for syllables, regardless of their notes.
    syllables: f32,
    /// Share of the syllables that are at the wrong note or missing, whatever their text.
    misplaced: f32,
    /// Share of the correctly placed syllables whose hyphens are wrong.
    hyphens: f32,
}

/// Smallest number of changes that turn one list into the other one.
fn distance<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let best = (diagonal + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            diagonal = std::mem::replace(&mut row[j + 1], best);
        }
    }
    row[b.len()]
}

fn measure(label: &str, page: &Page) -> Score {
    let truth = lyrics(&page.musicxml);
    // Not all verses are in every transcription.
    let verses: BTreeSet<&String> = truth.iter().map(|l| &l.verse).collect();
    let mut found = lyrics(&to_musicxml(&recognize(&page.image)));
    found.retain(|l| verses.contains(&l.verse));
    let lines = |all: &[Lyric]| {
        let mut out: BTreeMap<(String, usize), Vec<String>> = BTreeMap::new();
        for l in all {
            let text = l.text.replace('\'', "’");
            out.entry((l.verse.clone(), l.staff)).or_default().push(text);
        }
        out
    };
    let (a, b) = (lines(&truth), lines(&found));
    let (mut letters, mut all_letters, mut syllables) = (0, 0, 0);
    let none = Vec::new();
    for key in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        let (p, q) = (a.get(key).unwrap_or(&none), b.get(key).unwrap_or(&none));
        let joined = |l: &[String]| l.concat().chars().collect::<Vec<_>>();
        letters += distance(&joined(p), &joined(q));
        all_letters += joined(p).len();
        syllables += distance(p, q);
    }
    let place = |l: &Lyric| (l.verse.clone(), l.staff, l.measure, l.onset);
    let at: BTreeMap<_, _> = found.iter().map(|l| (place(l), l)).collect();
    let (mut misplaced, mut hyphens, mut wrong) = (0, 0, Vec::new());
    for l in &truth {
        match at.get(&place(l)) {
            None => misplaced += 1,
            Some(f) => {
                hyphens += usize::from(f.syllabic != l.syllabic);
                if f.text != l.text {
                    wrong.push(format!("{}→{}", l.text, f.text));
                }
            }
        }
    }
    let share = |n: usize, all: usize| n as f32 / all.max(1) as f32;
    let score = Score {
        letters: share(letters, all_letters),
        syllables: share(syllables, truth.len()),
        misplaced: share(misplaced, truth.len()),
        hyphens: share(hyphens, truth.len() - misplaced),
    };
    println!(
        "{label:32} {:3} syllables, found {:3}: errors {:4.1} % letters, {:4.1} % syllables, {:4.1} % notes, {:4.1} % hyphens   {}",
        truth.len(),
        found.len(),
        100.0 * score.letters,
        100.0 * score.syllables,
        100.0 * score.misplaced,
        100.0 * score.hyphens,
        wrong.join(" ")
    );
    score
}

#[test]
fn printed_lyrics() {
    let page = load("lyrics");
    let run = |(name, distort): &(&str, omr_testkit::Distortion)| measure(name, &distort(page.clone()));
    let run = &run;
    let scores: Vec<Score> = std::thread::scope(|scope| {
        let all: Vec<_> = CASES.iter().map(|case| scope.spawn(move || run(case))).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let mean = |of: fn(&Score) -> f32| scores.iter().map(of).sum::<f32>() / scores.len() as f32;
    assert!(mean(|s| s.letters) < 0.1);
    assert!(mean(|s| s.syllables) < 0.15);
    assert!(mean(|s| s.misplaced) < 0.1);
}

/// Needs the private pages.
#[test]
fn real_lyrics() {
    for (name, page) in load_real() {
        let score = measure(&name, &page);
        assert!(score.letters < 0.1 && score.misplaced < 0.1 && score.hyphens < 0.1);
    }
}

/// Pages whose transcription nobody has verified yet.
#[test]
#[ignore = "only for development"]
fn draft_lyrics() {
    for (name, page) in load_drafts() {
        measure(&name, &page);
    }
}

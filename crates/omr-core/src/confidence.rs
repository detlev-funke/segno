//! How sure the recognition is about each symbol, from 0 to 1.
//!
//! This is not a probability, but it puts doubtful symbols first. How well a shape matches says little by itself:
//! blurred notes are usually right. Whether the measure adds up says much more, because a missing, spurious or
//! misread note nearly always changes the sum.

use crate::chords::{ChordSymbol, harmony};
use crate::recognize::Page;
use crate::rhythm::Fit;

#[derive(Clone, Debug, Default)]
pub struct Confidence {
    pub staves: Vec<f32>,
    pub barlines: Vec<f32>,
    pub clefs: Vec<f32>,
    pub clef_changes: Vec<f32>,
    pub meter: f32,
    pub meter_changes: Vec<f32>,
    pub accidentals: Vec<f32>,
    pub rests: Vec<f32>,
    pub dynamics: Vec<f32>,
    pub articulations: Vec<f32>,
    pub hairpins: Vec<f32>,
    pub octaves: Vec<f32>,
    pub endings: Vec<f32>,
    pub jumps: Vec<f32>,
    pub key_changes: Vec<f32>,
    pub chords: Vec<f32>,
    pub directions: Vec<f32>,
    pub texts: Vec<f32>,
    pub fingerings: Vec<f32>,
    pub notes: Vec<f32>,
    pub curves: Vec<f32>,
}

/// Other text may have been typed, but should be looked at.
fn chord(c: &ChordSymbol) -> f32 {
    harmony(&c.text, false).map_or(0.0, |_| between(c.score, 0.35, 0.8))
}

/// Position of a score between the least that is accepted and what is usual.
fn between(score: f32, least: f32, usual: f32) -> f32 {
    ((score - least) / (usual - least)).clamp(0.0, 1.0)
}

/// Combines the shape with the check of the measure. Every range is below that of the better result.
fn checked(shape: f32, fit: Option<Fit>) -> f32 {
    let (low, high) = match fit {
        Some(Fit::Exact) => (0.6, 1.0),
        Some(Fit::Partial) => (0.45, 0.8),
        // There is no common length to compare with.
        None => (0.3, 0.8),
        Some(Fit::Corrected) => (0.25, 0.5),
        Some(Fit::Wrong) => (0.0, 0.35),
    };
    low + (high - low) * shape
}

pub fn confidence(page: &Page) -> Confidence {
    let fit = |staff: usize, measure: usize| {
        let mut all = page.rhythm.measures.iter();
        all.find(|m| m.staff == staff && m.measure == measure).map(|m| m.fit)
    };
    let notes = page.heads.iter().map(|h| {
        let shape = between(h.score, 0.7, 0.95) * h.kind.first().map_or(0.0, |k| between(k.p, 0.5, 0.95));
        if h.manual {
            1.0
        } else {
            checked(shape, fit(h.staff, h.measure))
        }
    });
    let rests = page.rests.iter().map(|r| {
        // Whole and half rests are plain rectangles, which match more easily.
        let shape = if r.value < 4 {
            between(r.score, 0.75, 0.85)
        } else {
            between(r.score, 0.5, 0.7)
        };
        if r.manual {
            1.0
        } else {
            checked(shape, fit(r.staff, r.measure))
        }
    });
    // A barline is right if the measures on both sides add up.
    let barlines = page.barlines.iter().map(|b| {
        let index = page.barlines.iter().filter(|o| o.staff == b.staff && o.x < b.x).count();
        let sides = [fit(b.staff, index), fit(b.staff, index + 1)];
        let sure = sides.into_iter().flatten().map(|f| checked(1.0, Some(f)));
        sure.min_by(f32::total_cmp).unwrap_or(checked(1.0, None))
    });
    Confidence {
        staves: page.staves.iter().map(|s| between(s.confidence, 0.8, 1.0)).collect(),
        barlines: barlines.collect(),
        clefs: page.clefs.iter().map(|c| between(c.score, 0.12, 0.45)).collect(),
        clef_changes: page.clef_changes.iter().map(|c| between(c.score, 0.25, 0.6)).collect(),
        meter: page.meter.as_ref().map_or(0.0, |m| between(m.score, 0.33, 0.7)),
        meter_changes: page
            .meter_changes
            .iter()
            .map(|c| between(c.meter.score, 0.33, 0.7))
            .collect(),
        accidentals: page.accidentals.iter().map(|a| between(a.score, 0.3, 0.5)).collect(),
        rests: rests.collect(),
        dynamics: page.dynamics.iter().map(|d| between(d.score, 0.5, 0.75)).collect(),
        articulations: page.articulations.iter().map(|a| between(a.score, 0.0, 0.6)).collect(),
        hairpins: page.hairpins.iter().map(|h| between(h.score, 0.55, 0.8)).collect(),
        octaves: page.octaves.iter().map(|o| between(o.score, 0.4, 0.9)).collect(),
        endings: page.endings.iter().map(|e| between(e.score, 0.55, 0.85)).collect(),
        jumps: page.jumps.iter().map(|j| between(j.score, 0.5, 0.8)).collect(),
        key_changes: page.key_changes.iter().map(|k| between(k.score, 0.3, 0.6)).collect(),
        chords: page.chords.iter().map(chord).collect(),
        directions: page.directions.iter().map(|d| between(d.score, 0.2, 0.6)).collect(),
        texts: page.texts.iter().map(|t| between(t.score, 0.5, 0.95)).collect(),
        fingerings: page.fingerings.iter().map(|f| between(f.score, 0.82, 0.95)).collect(),
        notes: notes.collect(),
        curves: page.curves.iter().map(|c| between(c.score, 0.6, 0.95)).collect(),
    }
}

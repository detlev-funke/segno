//! Heuristic recognition of printed sheet music, without ML.
//!
//! Status: milestone 3 – staves, systems, clefs, key and time signatures, barlines, accidentals, rests, dynamics,
//! notes, ties and slurs, written as MusicXML.
//! The overall concept is in `docs/OMR-DESIGN.md`.

pub mod accidentals;
pub mod articulations;
pub mod barlines;
pub mod binarize;
mod brackets;
mod breaths;
pub mod chords;
mod components;
pub mod confidence;
pub mod corrections;
mod cross_staff;
pub mod curves;
pub mod debug;
pub mod dewarp;
pub mod durations;
pub mod dynamics;
pub mod faint;
mod glyphs;
pub mod graces;
pub mod hairpins;
pub mod heads;
mod letters;
pub mod lyrics;
pub mod musicxml;
mod reading;
pub mod recognize;
pub mod rests;
pub mod rhythm;
pub mod runs;
mod samples;
mod shapes;
pub mod signatures;
pub mod staff;
pub mod symbols;
pub mod systems;
pub mod verticals;

pub use accidentals::{Accidental, AccidentalKind, assign_accidentals, detect_accidentals};
pub use articulations::{Articulation, ArticulationKind};
pub use barlines::{Barline, BarlineKind, detect_barlines, measure_index};
pub use binarize::{Binarization, BinaryImage, binarize, level};
pub use breaths::BREATH;
pub use chords::{ChordSymbol, Harmony, harmony, is_german, typed_chord};
pub use confidence::{Confidence, confidence};
pub use corrections::Corrections;
pub use curves::{Curve, CurveKind, detect_curves};
pub use dewarp::{DewarpOptions, StaffImage, dewarp};
pub use durations::detect_durations;
pub use dynamics::{Dynamic, detect_dynamics};
pub use faint::{find_staves, turned, turns};
pub use graces::Grace;
pub use hairpins::{Hairpin, HairpinKind};
pub use heads::{Alternative, Candidate, HeadKind, Known, NoteHead, StemDirection, detect_heads};
pub use lyrics::{Syllabic, Syllable};
pub use musicxml::{ChordPlace, Sound, chord_places, sounds, to_musicxml};
pub use recognize::{Page, Recognizer, recognize};
pub use rests::{Rest, detect_rests};
pub use rhythm::{Fit, LocalLength, MeasureCheck, Printed, Rhythm, check_rhythm};
pub use signatures::{Clef, ClefKind, Meter, MeterSymbol, detect_clefs, detect_keys, detect_meter};
pub use staff::{Polyline, Staff, detect_staves};
pub use symbols::clean_staves;
pub use systems::{System, detect_systems};
pub use verticals::Verticals;

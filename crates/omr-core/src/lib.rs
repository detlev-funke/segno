//! Heuristic recognition of printed sheet music, without ML.
//!
//! Status: milestone 2 – staves, straightening, barlines, accidentals, rests, dynamics, notes with
//! pitch step and value.
//! The overall concept is in `docs/OMR-DESIGN.md`.

pub mod accidentals;
pub mod barlines;
pub mod binarize;
pub mod debug;
pub mod dewarp;
pub mod durations;
pub mod dynamics;
mod glyphs;
pub mod heads;
pub mod recognize;
pub mod rests;
pub mod rhythm;
pub mod runs;
mod shapes;
pub mod staff;
pub mod symbols;
pub mod verticals;

pub use accidentals::{Accidental, AccidentalKind, assign_accidentals, detect_accidentals};
pub use barlines::{Barline, BarlineKind, detect_barlines, measure_index};
pub use binarize::{Binarization, BinaryImage, binarize, level};
pub use dewarp::{DewarpOptions, StaffImage, dewarp};
pub use durations::detect_durations;
pub use dynamics::{Dynamic, detect_dynamics};
pub use heads::{Candidate, HeadKind, Known, NoteHead, StemDirection, detect_heads};
pub use recognize::{Page, recognize};
pub use rests::{Rest, detect_rests};
pub use rhythm::{Fit, MeasureCheck, Rhythm, check_rhythm};
pub use staff::{Polyline, Staff, detect_staves};
pub use symbols::clean_staves;
pub use verticals::Verticals;

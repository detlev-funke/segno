//! Heuristic recognition of printed sheet music, without ML.
//!
//! Status: milestone 2 – staves, straightening, barlines, accidentals, dynamics, noteheads with their
//! pitch step.
//! The overall concept is in `docs/OMR-DESIGN.md`.

pub mod accidentals;
pub mod barlines;
pub mod binarize;
pub mod debug;
pub mod dewarp;
pub mod dynamics;
mod glyphs;
pub mod heads;
pub mod runs;
pub mod staff;
pub mod symbols;
pub mod verticals;

pub use accidentals::{Accidental, AccidentalKind, assign_accidentals, detect_accidentals};
pub use barlines::{Barline, BarlineKind, detect_barlines, measure_index};
pub use binarize::{Binarization, BinaryImage, binarize, level};
pub use dewarp::{DewarpOptions, StaffImage, dewarp};
pub use dynamics::{Dynamic, detect_dynamics};
pub use heads::{Candidate, HeadKind, NoteHead, StemDirection, detect_heads};
pub use staff::{Polyline, Staff, detect_staves};
pub use symbols::clean_staves;
pub use verticals::Verticals;

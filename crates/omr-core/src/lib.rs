//! Heuristische Erkennung gedruckter Notenblätter, ohne ML.
//!
//! Stand: Meilenstein 1 – Binarisierung, lokale Liniensystem-Erkennung und Geraderechnen.
//! Das Gesamtkonzept steht in `docs/OMR-DESIGN.md`.

pub mod binarize;
pub mod debug;
pub mod dewarp;
pub mod runs;
pub mod staff;

pub use binarize::{BinaryImage, Binarization, binarize};
pub use dewarp::{DewarpOptions, StaffImage, dewarp};
pub use staff::{Polyline, Staff, detect_staves};

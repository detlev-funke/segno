//! The whole recognition of a page in one call.

use crate::accidentals::{Accidental, assign_accidentals, detect_accidentals};
use crate::barlines::{Barline, detect_barlines};
use crate::binarize::{Binarization, BinaryImage, level};
use crate::durations::detect_durations;
use crate::dynamics::{Dynamic, detect_dynamics};
use crate::heads::{Known, NoteHead, detect_heads};
use crate::rests::{Rest, detect_rests};
use crate::rhythm::{Rhythm, check_rhythm};
use crate::staff::{Staff, detect_staves};
use crate::symbols::clean_staves;
use image::GrayImage;

/// Everything found on a page. Positions are in pixels of the image.
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub staves: Vec<Staff>,
    pub barlines: Vec<Barline>,
    pub dynamics: Vec<Dynamic>,
    pub accidentals: Vec<Accidental>,
    pub rests: Vec<Rest>,
    pub heads: Vec<NoteHead>,
    pub rhythm: Rhythm,
}

pub fn recognize(image: &GrayImage) -> Page {
    let gray = level(image, Binarization::Auto);
    let staves = detect_staves(&BinaryImage::from_level(&gray));
    let views = clean_staves(&gray, &staves);
    let barlines = detect_barlines(&views);
    let mut known = Known {
        dynamics: detect_dynamics(&views),
        accidentals: detect_accidentals(&views, &barlines),
        rests: detect_rests(&views, &barlines),
        barlines,
    };
    let mut heads = detect_heads(&views, &known);
    known.accidentals = assign_accidentals(&mut heads, known.accidentals, &views);
    detect_durations(&views, &mut known, &mut heads);
    let rhythm = check_rhythm(&staves, &known.barlines, &mut heads, &known.rests);
    Page {
        rhythm,
        staves,
        barlines: known.barlines,
        dynamics: known.dynamics,
        accidentals: known.accidentals,
        rests: known.rests,
        heads,
    }
}

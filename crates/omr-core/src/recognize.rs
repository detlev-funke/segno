//! The whole recognition of a page in one call.

use crate::accidentals::{Accidental, assign_accidentals, detect_accidentals};
use crate::barlines::{Barline, detect_barlines};
use crate::binarize::{Binarization, BinaryImage, level};
use crate::durations::detect_durations;
use crate::dynamics::{Dynamic, detect_dynamics};
use crate::heads::{Known, NoteHead, detect_heads};
use crate::rests::{Rest, detect_rests};
use crate::rhythm::{Rhythm, check_rhythm};
use crate::signatures::{Clef, Meter, detect_clefs, detect_keys, detect_meter};
use crate::staff::{Staff, detect_staves};
use crate::symbols::clean_staves;
use crate::systems::{System, detect_systems, unify_barlines};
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
    pub systems: Vec<System>,
    /// One clef for each staff, one key for each system (number of sharps, negative for flats).
    pub clefs: Vec<Clef>,
    pub keys: Vec<i32>,
    pub meter: Option<Meter>,
}

pub fn recognize(image: &GrayImage) -> Page {
    let gray = level(image, Binarization::Auto);
    let staves = detect_staves(&BinaryImage::from_level(&gray));
    let views = clean_staves(&gray, &staves);
    let mut barlines = detect_barlines(&views);
    let systems = detect_systems(&gray, &staves, &barlines);
    let clefs = detect_clefs(&views, &systems);
    // The C clef contains strokes that look like a barline.
    barlines.retain(|b| b.u0 > clefs[b.staff].end || clefs[b.staff].score == 0.0);
    unify_barlines(&systems, &staves, &mut barlines);
    let mut signs = detect_accidentals(&views, &barlines);
    let (keys, key_signs) = detect_keys(&views, &systems, &clefs, &mut signs);
    let mut known = Known {
        dynamics: detect_dynamics(&views),
        rests: detect_rests(&views, &barlines),
        meter: detect_meter(&views, &systems, &clefs, &key_signs, &barlines),
        accidentals: signs.iter().chain(&key_signs).copied().collect(),
        barlines,
    };
    let mut heads = detect_heads(&views, &known);
    known.accidentals = assign_accidentals(&mut heads, signs, &views);
    known.accidentals.extend(key_signs);
    detect_durations(&views, &mut known, &mut heads);
    let rhythm = check_rhythm(
        &staves,
        &known.barlines,
        &mut heads,
        &known.rests,
        known.meter.as_ref().map(Meter::length),
    );
    Page {
        rhythm,
        staves,
        barlines: known.barlines,
        dynamics: known.dynamics,
        accidentals: known.accidentals,
        rests: known.rests,
        heads,
        systems,
        clefs,
        keys,
        meter: known.meter,
    }
}

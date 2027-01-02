//! The whole recognition of a page.

use crate::accidentals::{
    Accidental, add_double_sharps, add_expected, add_in_chords, assign_accidentals, complete_at_graces,
    detect_accidentals, is_dotted_note, is_head_on_ledgers, join_flats, without_rests,
};
use crate::arpeggios::detect_arpeggios;
use crate::articulations::{Articulation, ArticulationKind, detect_articulations, dots_at_fingerings, without_tips};
use crate::barlines::{Barline, BarlineKind, detect_barlines};
use crate::binarize::{
    Binarization, BinaryImage, fill_pores, keep_hole, level, longest_hole, unevenness, without_dots,
};
use crate::brackets::mark_brackets;
use crate::breaths::{BREATH, detect_breaths};
use crate::chord_brackets::detect_chord_brackets;
use crate::chords::{ChordSymbol, detect_chords};
use crate::corrections::{self, Change, Corrections, StaffFrame, Titles};
use crate::cross_staff::{cross_staves, first_notes_beside, groups_between};
use crate::curves::{Curve, CurveKind, OpenCurve, complete, detect_curves, is_inside, without_letters};
use crate::dewarp::DewarpOptions;
use crate::directions::{Direction, detect_directions, without_marks, without_terms};
use crate::document::printed_names;
use crate::dot_places::find_dot_places;
use crate::durations::{detect_durations, dots_of_rests, join_beams};
use crate::dynamics::{
    Dynamic, cut_off_marks, detect_dynamics, detect_inside, is_flag, marks_at_hairpins, settle_doubtful,
};
use crate::endings::Ending;
use crate::extenders::find_extenders;
use crate::faint::find_staves;
use crate::fingerings::{Digit, Fingering, assign_digits, detect_digits};
use crate::glissandos::detect_glissandos;
use crate::graces::{mark_graces, slashed_graces};
use crate::hairpins::{Hairpin, assign_hairpins, detect_hairpins};
use crate::heads::{
    HeadKind, Known, NoteHead, StemDirection, add_written_signs, end_stems_at_letters, has_crosses, heads_on_staff,
    is_open, merge_heads, move_to_heads, settle, wholes_in_empty_measures, without_chords, without_sign_stems,
    without_unread_keys, without_written_heads, without_written_lyrics, without_written_meter, without_written_stems,
};
use crate::jumps::Jump;
use crate::key_changes::{KeyChange, detect_key_changes, key_at, take_signs};
use crate::lyrics::{Syllable, Text, assign_lyrics, read_text};
use crate::margin::Margins;
use crate::musicxml::{sounds, usual_meter};
use crate::octaves::{OctaveLine, detect_octaves};
use crate::ornaments::{detect_tremolos, detect_trills};
use crate::part_names::detect_part_names;
use crate::pedals::{PedalLine, hooks_before_simile, is_pedal, pedals_in_words};
use crate::prose::{TextLine, places, read_prose};
use crate::repeats::Repeats;
use crate::rests::{
    Rest, add_first, confirm_above_small_notes, confirm_below_notes, confirm_small, confirm_together, detect_rests,
    free_doubtful, rests_in_empty_measures, torn_eighths, without_dashes, without_key_signs, without_signs,
};
use crate::rhythm::{LocalLength, Printed, Rhythm, check_rhythm};
use crate::sharpen::sharpened;
use crate::signatures::{
    Clef, Meter, MeterChange, MeterSymbol, WrittenMeter, detect_clef_changes, detect_clefs, detect_keys, detect_meter,
    detect_meters, written_meter,
};
use crate::single_lines::{add_single_lines, without_tablatures};
use crate::small_rests::rests_of_small_voices;
use crate::staff::Staff;
use crate::symbols::{CleanStaff, TALLER, clean_staves};
use crate::systems::{System, complete_barlines, detect_systems, staff_of_mark, unify_barlines};
use crate::trill_lines::{TrillLine, detect_trill_lines};
use image::GrayImage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Everything found on a page. Positions are in pixels of the image.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Page {
    pub staves: Vec<Staff>,
    pub barlines: Vec<Barline>,
    pub dynamics: Vec<Dynamic>,
    pub accidentals: Vec<Accidental>,
    pub rests: Vec<Rest>,
    pub heads: Vec<NoteHead>,
    /// Ties and slurs.
    pub curves: Vec<Curve>,
    /// Those that go on at the page before or after this one.
    pub open_curves: Vec<OpenCurve>,
    pub hairpins: Vec<Hairpin>,
    pub octaves: Vec<OctaveLine>,
    pub articulations: Vec<Articulation>,
    pub rhythm: Rhythm,
    pub systems: Vec<System>,
    /// One clef for each staff, one key for each system (number of sharps, negative for flats).
    pub clefs: Vec<Clef>,
    /// Other clefs within the lines, from left to right for each staff.
    pub clef_changes: Vec<Clef>,
    pub keys: Vec<i32>,
    /// Other keys within the lines, sorted by system and measure.
    pub key_changes: Vec<KeyChange>,
    pub endings: Vec<Ending>,
    pub jumps: Vec<Jump>,
    pub meter: Option<Meter>,
    /// Other time signatures within the piece, in reading order.
    pub meter_changes: Vec<MeterChange>,
    pub titles: Titles,
    pub lyrics: Vec<Syllable>,
    pub chords: Vec<ChordSymbol>,
    /// Tempo, expression and other words beside the staves
    pub directions: Vec<Direction>,
    /// Titles, names, further verses and other text that is not sung. It takes a while, see [`Recognizer::read_texts`].
    pub texts: Vec<TextLine>,
    /// The digits 1 to 5 at the notes, for the fingers
    pub fingerings: Vec<Fingering>,
    /// Brackets for the pedal below the staves
    #[serde(default)]
    pub pedal_lines: Vec<PedalLine>,
    /// Wavy lines behind trills
    #[serde(default)]
    pub trill_lines: Vec<TrillLine>,
}

impl Page {
    /// Number of sharps in a measure of a system, negative for flats.
    pub fn key_at(&self, system: usize, measure: usize) -> i32 {
        key_at(&self.key_changes, self.keys[system], system, measure)
    }

    /// The clef that is valid at a place in a staff.
    pub fn clef_at(&self, staff: usize, x: f32) -> &Clef {
        let mut changes = self.clef_changes.iter();
        changes
            .rfind(|c| c.staff == staff && c.x < x)
            .unwrap_or(&self.clefs[staff])
    }
}

/// Handwriting and small photos have their own rules for ragged heads.
fn may_have_pores(views: &[CleanStaff]) -> bool {
    // A few small staves do not make a small photo.
    let coarse = views.iter().filter(|v| v.is_coarse()).count();
    2 * coarse < views.len() && !views.iter().any(|v| v.written)
}

/// Are many stems of the black heads only dotted lines, as in copies of copies? Their heads can be black all over.
fn has_broken_stems(level: &GrayImage, staves: &[Staff], found: &[Vec<NoteHead>]) -> bool {
    const MIN_STEMS: usize = 10;
    const MIN_SCORE: f32 = 0.8;
    /// Share of the broken ones. Good prints have up to 0.13, one photo has 0.2, worn copies have more than 0.23.
    const MIN_SHARE: f32 = 0.22;
    /// Gray of a row without ink
    const BARE: u8 = 110;
    /// Share of such rows in a broken stem
    const MAX_BARE: f32 = 0.15;
    /// Typical gray of the stems. In pale photos, which have 88 or more, such rows mean nothing; worn copies have up to 58.
    const MAX_GRAY: u8 = 70;
    let clear = |h: &&NoteHead| {
        h.kind[0].value == HeadKind::Filled && h.size == 1.0 && !h.cross && h.stem.is_some() && h.score > MIN_SCORE
    };
    let clear = found.iter().flatten().filter(clear);
    let stems: Vec<Vec<u8>> = clear
        .map(|h| rows_of_stem(level, h, staves[h.staff].spacing_at(h.x)))
        .collect();
    if stems.len() < MIN_STEMS {
        return false;
    }
    let mut inks: Vec<u8> = stems
        .iter()
        .filter_map(|rows| rows.get(rows.len() / 5).copied())
        .collect();
    inks.sort_unstable();
    let pale = inks.get(inks.len() / 2).is_none_or(|&ink| ink > MAX_GRAY);
    let is_broken = |rows: &&Vec<u8>| {
        let bare = rows.iter().filter(|&&gray| gray >= BARE).count();
        bare as f32 > MAX_BARE * rows.len() as f32
    };
    !pale && stems.iter().filter(is_broken).count() as f32 >= MIN_SHARE * stems.len() as f32
}

/// Gray of the stem beside this head in the rows that every stem has, from dark to light
fn rows_of_stem(level: &GrayImage, h: &NoteHead, s: f32) -> Vec<u8> {
    /// Distance from the head
    const PART: (f32, f32) = (0.6, 2.6);
    const SIDE: f32 = 0.55;
    const REACH: f32 = 0.3;
    let up = if h.stem == Some(StemDirection::Up) { 1.0 } else { -1.0 };
    let x = h.x + up * SIDE * s;
    let columns = (x - REACH * s).max(0.0) as u32..=(x + REACH * s).max(0.0) as u32;
    let darkest = |d: i32| {
        let y = (h.y - up * d as f32).max(0.0) as u32;
        let gray = columns.clone().filter_map(|x| level.get_pixel_checked(x, y));
        gray.map(|p| p[0]).min().unwrap_or(0)
    };
    let mut rows: Vec<u8> = ((PART.0 * s) as i32..(PART.1 * s) as i32).map(darkest).collect();
    rows.sort_unstable();
    rows
}

/// Copies of copies have black heads with many white pores. If the heads found so far are like that, the page without them.
fn without_pores(
    level: &GrayImage,
    staves: &[Staff],
    views: &[CleanStaff],
    found: &[Vec<NoteHead>],
    signs: &[Accidental],
) -> Option<GrayImage> {
    /// Spread of the gray in the heads. Good prints have up to 0.063, blurred worn copies more than 0.067.
    const MIN_UNEVEN: f32 = 0.065;
    const MIN_HEADS: usize = 10;
    /// Length of a hole that is too long for a pore, in staff spacings, and the score of its head
    const MIN_HOLE: f32 = 0.35;
    const MIN_CLEAR: f32 = 0.8;
    /// Spread of the gray in a hollow head. Black ones with long cracks have up to 0.18, those with narrow holes more than 0.23.
    const MIN_HOLLOW: f32 = 0.21;
    let mut spacings: Vec<f32> = staves.iter().map(|s| s.spacing_at((s.x0 + s.x1) / 2.0)).collect();
    spacings.sort_by(f32::total_cmp);
    let black = || {
        let black = |h: &&NoteHead| h.kind[0].value == HeadKind::Filled && h.size == 1.0 && !h.cross;
        found.iter().flatten().filter(black)
    };
    if black().count() < MIN_HEADS {
        return None;
    }
    // Gaps at the rims of the heads say nothing: in small scans, filling them makes 3 % more ink.
    let heads = black().map(|h| (h.x, h.y, staves[h.staff].spacing_at(h.x)));
    if unevenness(level, heads) < MIN_UNEVEN {
        return None;
    }
    let mut solid = fill_pores(level, spacings[spacings.len() / 2]);
    // A ledger line divides the hole of a half note into two that are hardly larger than pores.
    // The gaps between the arms of an x are as small.
    let crosses = has_crosses(found.iter().flatten());
    let narrow = |h: &NoteHead| {
        let clear = h.kind[0].value != HeadKind::Filled && !h.cross && h.score >= MIN_CLEAR;
        let s = staves[h.staff].spacing_at(h.x);
        let uneven = || unevenness(level, std::iter::once((h.x, h.y, s)));
        clear && longest_hole(level, (h.x, h.y), s) >= MIN_HOLE && uneven() >= MIN_HOLLOW
    };
    let open = |h: &&NoteHead| is_open(h, &found[h.staff], &views[h.staff]) || crosses && h.cross || narrow(h);
    for h in found.iter().flatten().filter(open) {
        keep_hole(level, &mut solid, (h.x, h.y), staves[h.staff].spacing_at(h.x));
    }
    // Nor are the gaps between the strokes of a sharp or natural larger.
    for a in signs {
        let (x0, x1) = ((a.x - a.half_width) as u32, (a.x + a.half_width) as u32);
        let (y0, y1) = ((a.y - a.above) as u32, (a.y + a.below) as u32);
        for (x, y) in
            (y0..=y1.min(level.height() - 1)).flat_map(|y| (x0..=x1.min(level.width() - 1)).map(move |x| (x, y)))
        {
            solid.put_pixel(x, y, *level.get_pixel(x, y));
        }
    }
    Some(solid)
}

/// Takes the filling back around double barlines and repeats: the gaps between their lines and dots are hardly larger than pores.
fn keep_repeats(level: &GrayImage, solid: &mut GrayImage, views: &[CleanStaff], barlines: &[Barline]) {
    /// Width of the dots with the gap between them and the lines, in staff spacings
    const DOTS: f32 = 1.3;
    for b in barlines.iter().filter(|b| b.kind != BarlineKind::Single) {
        let staff = &views[b.staff].staff;
        let half = ((b.u1 - b.u0) / 2.0 / views[b.staff].spacing + DOTS) * staff.spacing_at(b.x);
        let range = |from: f32, to: f32, end: u32| from.max(0.0) as u32..(to.max(0.0) as u32 + 1).min(end);
        for y in range(staff.y_at(-2.0, b.x), staff.y_at(2.0, b.x), level.height()) {
            for x in range(b.x - half, b.x + half, level.width()) {
                solid.put_pixel(x, y, *level.get_pixel(x, y));
            }
        }
    }
}

pub fn recognize(image: &GrayImage) -> Page {
    Recognizer::new(image).run(&Corrections::default())
}

/// Recognizes the same page again and again while it is being corrected. Steps whose input did not change are not
/// repeated.
#[derive(Clone)]
pub struct Recognizer {
    level: GrayImage,
    /// The same without the pores in the heads of worn copies, for everything but text, if it was needed.
    solid: Option<GrayImage>,
    /// The rests that were found before that, see [`add_first`]
    first_rests: Vec<Rest>,
    /// It is known whether it is needed.
    checked: bool,
    /// Thin strokes of the copy are broken, see [`has_broken_stems`].
    broken: bool,
    detected: Vec<Staff>,
    staves: Vec<Staff>,
    /// Corrections that `staves` contain.
    changes: Vec<Change<StaffFrame>>,
    /// The white dots in black areas of old prints are gone.
    filled: bool,
    /// Some views were enlarged, see [`is_cut_off`].
    taller: bool,
    views: Vec<CleanStaff>,
    cache: Cache,
}

/// Results that depend on the staves and the input they are stored with.
#[derive(Clone, Default)]
struct Cache {
    barlines: Memo<(), Vec<Barline>>,
    dynamics: Memo<(), Vec<Dynamic>>,
    hairpins: Memo<bool, Vec<Hairpin>>,
    octaves: Memo<(Vec<System>, Vec<Clef>), Vec<OctaveLine>>,
    chords: Memo<Vec<System>, Vec<ChordSymbol>>,
    /// Taller views of some staves.
    gaps: Option<Vec<(usize, CleanStaff)>>,
    clefs: Memo<Vec<System>, Vec<Clef>>,
    clef_changes: Memo<ClefInput, Vec<Clef>>,
    accidentals: Memo<(Vec<Barline>, bool), Vec<Accidental>>,
    rests: Memo<(Vec<Barline>, bool), Vec<Rest>>,
    repeats: Memo<(Vec<System>, Vec<Clef>), Repeats>,
    meter: Memo<MeterInput, (Option<Meter>, Vec<MeterChange>)>,
    /// For each staff.
    heads: Vec<Memo<Known, Vec<NoteHead>>>,
    /// The same for the marks within the lines of old prints, by the areas of the other symbols
    inside: Vec<Memo<Vec<[f32; 4]>, Vec<Dynamic>>>,
    /// As it was read before any symbol was corrected.
    text: Option<Text>,
    /// The margins of the staves until the directions are read
    paper: Option<Margins>,
    /// Read from the paper that is left then
    directions: Option<Vec<Direction>>,
    /// Digits for the fingers, found before any symbol was corrected
    digits: Option<Vec<Digit>>,
    /// See [`Recognizer::read_texts`]
    texts: Option<Vec<TextLine>>,
    /// Lines of the names in front of the staves
    names: Memo<Vec<System>, Vec<TextLine>>,
    /// See [`Recognizer::known_places`]
    known: Option<Vec<[f32; 4]>>,
}

type ClefInput = (Vec<System>, Vec<Barline>, Vec<Clef>);
type MeterInput = (Vec<System>, Vec<Clef>, Vec<Accidental>, Vec<Barline>);

/// Last result of a step together with its input.
#[derive(Clone)]
struct Memo<K, V>(Option<(K, V)>);

impl<K, V> Default for Memo<K, V> {
    fn default() -> Self {
        Self(None)
    }
}

impl<K: PartialEq, V: Clone> Memo<K, V> {
    fn get(&mut self, key: K, step: impl FnOnce(&K) -> V) -> V {
        match &self.0 {
            Some((k, value)) if *k == key => value.clone(),
            _ => {
                let value = step(&key);
                self.0 = Some((key, value.clone()));
                value
            }
        }
    }
}

/// Do several stems of a staff end at the edge of its view? Then their beams are outside.
fn is_cut_off(view: &CleanStaff, heads: &[NoteHead]) -> bool {
    const MIN_STEMS: usize = 3;
    /// Heads far from the staff, in steps.
    const MIN_STEP: i32 = 7;
    let near = 0.3 * view.spacing;
    let height = view.cover.height() as f32;
    let at_edge = |h: &&NoteHead| match (h.stem, h.tip) {
        (Some(StemDirection::Up), Some((_, y))) => h.step >= MIN_STEP && y <= near,
        (Some(StemDirection::Down), Some((_, y))) => h.step <= -MIN_STEP && y >= height - near,
        _ => false,
    };
    heads.iter().filter(at_edge).count() >= MIN_STEMS || has_many_ledger_lines(view)
}

/// Five ledger lines above each other: the head is at the edge of the view or beyond it.
fn has_many_ledger_lines(view: &CleanStaff) -> bool {
    const LINES: i32 = 5;
    const MIN_LINE: f32 = 0.6;
    const MAX_BETWEEN: f32 = 0.1;
    let (s, cover) = (view.spacing, &view.cover);
    let (w, h) = (cover.width(), cover.height() as i32);
    let half = (0.5 * s) as usize;
    // Darkest row close to this height
    let row = |x: usize, y: f32, reach: i32| {
        let mean = |y: i32| (x - half..=x + half).map(|x| cover.at(x, y as usize)).sum::<f32>() / (2 * half + 1) as f32;
        let rows = (y as i32 - reach..=y as i32 + reach).filter(|y| (0..h).contains(y));
        rows.map(mean).fold(0.0, f32::max)
    };
    let stack = |x: usize, side: i32| {
        (1..=LINES).all(|k| row(x, view.step_y(side * (4 + 2 * k)), 2) >= MIN_LINE)
            && (1..LINES).all(|k| row(x, view.step_y(side * (5 + 2 * k)), 2) <= MAX_BETWEEN)
    };
    (half..w - half).step_by(3).any(|x| stack(x, 1) || stack(x, -1))
}

/// Taller views of the staves that are so far from the next one that both views end in the middle of the gap.
fn views_of_gaps(views: &[CleanStaff], level: &GrayImage) -> Vec<(usize, CleanStaff)> {
    const GAPS: std::ops::Range<f32> = 10.0..14.0;
    /// Largest height of a mark
    const MARK: f32 = 3.5;
    let gap = |i: usize| {
        let (a, b) = (&views[i].staff, &views[i + 1].staff);
        let x = (a.x0 + a.x1) / 2.0;
        (b.center_y(x) - a.center_y(x)) / a.spacing_at(x) - 4.0
    };
    let wide = (1..views.len()).map(|i| i - 1).filter(|&i| GAPS.contains(&gap(i)));
    let mut out = Vec::new();
    for i in wide {
        out.push((i, views[i].taller(level, TALLER)));
        // Marks can still be cut off at the end of this view. What is so far below its staff belongs to the next one.
        let margin = gap(i) - DewarpOptions::default().margin_y + MARK;
        if margin > TALLER + 0.1 {
            out.push((i + 1, views[i].taller(level, margin)));
        }
    }
    out
}

impl Recognizer {
    pub fn new(image: &GrayImage) -> Self {
        let mut leveled = level(image, Binarization::Auto);
        let mut detected = find_staves(image, &leveled);
        if let Some(sharp) = sharpened(image, &detected) {
            leveled = level(&sharp, Binarization::Auto);
            detected = find_staves(&sharp, &leveled);
        }
        let lines = BinaryImage::from_level(&leveled);
        detected = add_single_lines(&lines, without_tablatures(&lines, detected));
        Self {
            views: clean_staves(&leveled, &detected),
            staves: detected.clone(),
            detected,
            level: leveled,
            solid: None,
            first_rests: Vec::new(),
            checked: false,
            broken: false,
            changes: Vec::new(),
            filled: false,
            taller: false,
            cache: Cache::default(),
        }
    }

    /// The page with even paper and ink, as the text is read from it
    pub fn level(&self) -> &GrayImage {
        &self.level
    }

    /// Reads the text that is not sung and adds it to the page, the last result of [`Recognizer::run`]. From then on, this
    /// one adds it as well. It takes about half as long as the notes, and they do not depend on it.
    pub fn read_texts(&mut self, page: &mut Page, by_hand: &Corrections) {
        if self.cache.texts.is_none() {
            self.cache.texts = Some(read_prose(&self.level, &page.staves, &self.known_places(page)));
        }
        self.add_texts(page, by_hand);
    }

    /// Boxes of the symbols of the page, around which the other text is read. They are those that were recognized, so that
    /// the text does not depend on the corrections: a syllable that was removed is still no title.
    pub fn known_places(&self, page: &Page) -> Vec<[f32; 4]> {
        self.cache.known.clone().unwrap_or_else(|| places(page))
    }

    /// Takes over the text if it was read elsewhere, with [`read_prose`].
    pub fn set_texts(&mut self, texts: Vec<TextLine>) {
        self.cache.texts = Some(texts);
    }

    fn add_texts(&self, page: &mut Page, by_hand: &Corrections) {
        page.texts = self.cache.texts.clone().unwrap_or_default();
        if let Some((_, names)) = &self.cache.names.0 {
            page.texts.retain(|t| !names.iter().any(|n| t.has(n.x, n.y)));
            page.texts.extend(names.iter().cloned());
        }
        // Such a word was read both as a direction and as a text.
        let words = self.cache.directions.as_deref().unwrap_or_default();
        page.texts.retain(|t| !words.iter().any(|d| t.is_same_as(d)));
        // The jump says the same as its line, unless that goes on.
        page.texts
            .retain(|t| !page.jumps.iter().any(|j| t.has(j.x, j.y) && !t.says_more(j)));
        corrections::texts(&mut page.texts, &by_hand.texts, &page.staves);
        let printed = printed_names(page);
        page.titles = Titles::with_texts(&by_hand.titles, &page.texts);
        let own = &mut page.titles.parts;
        own.resize(own.len().max(printed.len()), String::new());
        for (own, printed) in own.iter_mut().zip(printed) {
            if own.is_empty() {
                *own = printed;
            }
        }
    }

    pub fn run(&mut self, by_hand: &Corrections) -> Page {
        if self.changes != by_hand.staves {
            self.staves = self.detected.clone();
            corrections::staves(&mut self.staves, &by_hand.staves, &BinaryImage::from_level(&self.level));
            self.views = clean_staves(self.solid.as_ref().unwrap_or(&self.level), &self.staves);
            self.changes = by_hand.staves.clone();
            self.taller = false;
            // The other texts were read around the staves that were found.
            self.cache = Cache {
                texts: self.cache.texts.take(),
                ..Cache::default()
            };
        }
        // Reading the text takes long and needs the other symbols. It uses them as they were recognized, so that it
        // neither has to be repeated after a correction nor depends on the order of the corrections.
        let untouched = Corrections {
            staves: by_hand.staves.clone(),
            ..Corrections::default()
        };
        if self.cache.text.is_none() && *by_hand != untouched {
            self.run(&untouched);
        }
        let (staves, views, cache) = (&self.staves, &self.views, &mut self.cache);

        let mut barlines = cache.barlines.get((), |_| detect_barlines(views));
        let mut systems = detect_systems(&self.level, staves, &barlines);
        corrections::systems(&mut systems, &by_hand.joints, staves);
        let mut clefs = cache.clefs.get(systems.clone(), |systems| detect_clefs(views, systems));
        if !self.filled && clefs.iter().any(|c| c.old) {
            let spacing = staves.iter().map(|s| s.spacing_at((s.x0 + s.x1) / 2.0));
            self.level = without_dots(&self.level, spacing.fold(0.0, f32::max));
            self.views = clean_staves(&self.level, &self.staves);
            self.cache = Cache::default();
            self.filled = true;
            return self.run(by_hand);
        }
        corrections::clefs(&mut clefs, &by_hand.clefs, views);
        let chords = &mut cache.chords;
        let mut chords = chords.get(systems.clone(), |systems| detect_chords(&self.level, views, systems));
        // The C clef contains strokes that look like a barline.
        barlines.retain(|b| b.u0 > clefs[b.staff].end || clefs[b.staff].score == 0.0);
        without_written_stems(views, &systems, &mut barlines);
        complete_barlines(&self.level, &systems, views, &mut barlines);
        unify_barlines(&systems, views, &mut barlines);
        corrections::barlines(&mut barlines, &by_hand.barlines, views, &systems);

        let input = (systems.clone(), clefs.clone());
        let mut repeats = cache.repeats.get(input, |(systems, clefs)| {
            let (found, paper) = Repeats::detect(&self.level, views, systems, clefs);
            cache.paper = paper.filter(|_| cache.directions.is_none());
            found
        });
        repeats.remove_chords(&chords);
        repeats.assign(views, &systems, &barlines);
        corrections::endings(&mut repeats.endings, &by_hand.endings, views, &barlines);
        corrections::jumps(&mut repeats.jumps, &by_hand.jumps, views, &barlines);
        chords.retain(|c| !repeats.contains(c.x, c.y));
        let mut labels = chords.clone();
        labels.retain(|c| !corrections::is_no_chord(c, &by_hand.chords, views));
        // Their letters are no other symbols.
        labels.extend(repeats.as_text());
        let on_chord = |x: f32, y: f32| labels.iter().any(|c| c.contains(x, y));

        let input = (systems.clone(), barlines.clone(), clefs.clone());
        let changes = &mut cache.clef_changes;
        let mut clef_changes = changes.get(input, |(systems, bars, clefs)| {
            detect_clef_changes(views, systems, bars, clefs)
        });
        corrections::clef_changes(&mut clef_changes, &by_hand.clef_changes, views);
        let on_clef = |x: f32, y: f32| clef_changes.iter().any(|c| c.contains(x, y));

        let accidentals = &mut cache.accidentals;
        let old = clefs.iter().any(|c| c.old);
        let input = (barlines.clone(), old);
        let mut signs = accidentals.get(input, |(bars, old)| detect_accidentals(views, bars, *old));
        add_written_signs(views, &mut signs);
        signs.retain(|a| {
            let taken = on_clef(a.x, a.y) || on_chord(a.x, a.y);
            !taken && (old || !is_dotted_note(a, &views[a.staff]) && !is_head_on_ledgers(a, &views[a.staff]))
        });
        corrections::accidentals(&mut signs, &by_hand.accidentals, views);
        let fixed = corrections::keys(&by_hand.keys, views, &systems);
        let (keys, key_signs) = detect_keys(views, &systems, &clefs, &mut signs, &fixed);
        let mut key_changes = detect_key_changes(views, &systems, &barlines, &clefs, &clef_changes, &keys, &signs);
        corrections::key_changes(&mut key_changes, &by_hand.key_changes, views, &systems, &barlines);
        let new_keys = take_signs(&key_changes, &mut signs, &mut barlines, views);
        let input = (systems.clone(), clefs.clone(), key_signs.clone(), barlines.clone());
        let (meter, meter_changes) = cache.meter.get(input, |(systems, clefs, keys, bars)| {
            if old {
                return (detect_meter(views, systems, clefs, keys, bars), Vec::new());
            }
            detect_meters(views, systems, clefs, keys, bars)
        });

        // The stems of two 4 touch each other and look like a barline.
        let is_line = |b: &Barline| matches!(b.kind, BarlineKind::Single | BarlineKind::Final);
        barlines.retain(|b| !is_line(b) || !meter.iter().any(|m| m.contains(b.x, b.y)));

        // What is in the middle of a wide gap between two staves would be cut off in both views.
        let gaps = cache.gaps.get_or_insert_with(|| views_of_gaps(views, &self.level));
        let all_views = || views.iter().enumerate().chain(gaps.iter().map(|(i, view)| (*i, view)));
        let mut dynamics = cache.dynamics.get((), |_| detect_dynamics(all_views(), old));
        dynamics.retain(|d| !on_chord(d.x, d.y));
        let hairpins = cache.hairpins.get(old, |&old| detect_hairpins(all_views(), old));
        settle_doubtful(&mut dynamics, &systems, views);
        dynamics.extend(marks_at_hairpins(&hairpins, &dynamics, views));
        dynamics.extend(cut_off_marks(&dynamics, &systems, views));

        let input = (barlines.clone(), old);
        let mut rests = cache.rests.get(input, |(bars, old)| detect_rests(views, bars, *old));
        let meters = || meter.iter().chain(meter_changes.iter().map(|c| &c.meter));
        let on_meter = |r: &Rest| meters().any(|m| m.contains(r.x, r.y));
        rests.retain(|r| !on_clef(r.x, r.y) && !on_meter(r) && !on_chord(r.x, r.y));
        without_key_signs(&mut rests, &key_signs);
        if !old {
            rests.extend(torn_eighths(&rests, &systems, views, &barlines));
        }
        confirm_together(&mut rests, &systems, staves);
        let mut doubtful: Vec<Rest> = rests.extract_if(.., |r| r.doubtful).collect();
        corrections::rests(&mut rests, &by_hand.rests, views, &barlines);
        without_rests(&mut signs, &rests);
        let breaths = detect_breaths(views, &rests, &signs, old);
        dynamics.extend(breaths.into_iter().filter(|b| !on_chord(b.x, b.y)));
        dynamics.extend(repeats.pedals.iter().cloned());
        corrections::dynamics(&mut dynamics, &by_hand.dynamics, views);

        let mut known = Known {
            dynamics,
            rests,
            meter: corrections::meter(meter, by_hand.meter),
            meter_changes,
            accidentals: signs.iter().chain(&key_signs).chain(&new_keys).copied().collect(),
            barlines,
            clefs: clefs.clone(),
            clef_changes,
            old,
            worn: self.solid.is_some(),
            broken: self.broken,
            articulations: Vec::new(),
            fingerings: Vec::new(),
        };
        cache.heads.resize_with(views.len(), Memo::default);
        let found = cache.heads.iter_mut().enumerate();
        let found = found.map(|(i, memo)| memo.get(known.around(i), |known| heads_on_staff(views, i, known)));
        let found: Vec<Vec<NoteHead>> = found.collect();
        if !self.checked && !old {
            self.checked = true;
            if may_have_pores(views) {
                self.solid = without_pores(&self.level, staves, views, &found, &known.accidentals);
                if let Some(solid) = &mut self.solid {
                    keep_repeats(&self.level, solid, views, &known.barlines);
                }
                self.broken = self.solid.is_some() || has_broken_stems(&self.level, staves, &found);
            }
            if self.broken {
                self.first_rests = known.rests.iter().chain(&doubtful).copied().collect();
                if let Some(solid) = &self.solid {
                    self.views = clean_staves(solid, &self.staves);
                }
                self.taller = false;
                self.cache = Cache::default();
                return self.run(by_hand);
            }
        }
        let cut_off: Vec<usize> = (0..views.len()).filter(|&i| is_cut_off(&views[i], &found[i])).collect();
        if !self.taller && !old && !cut_off.is_empty() {
            self.taller = true;
            self.cache = Cache {
                // They do not depend on the height of the views.
                chords: std::mem::take(&mut self.cache.chords),
                ..Cache::default()
            };
            for i in cut_off {
                self.views[i] = self.views[i].taller(self.solid.as_ref().unwrap_or(&self.level), TALLER);
            }
            return self.run(by_hand);
        }
        let mut heads = merge_heads(found, views, &known.barlines, old);
        heads.retain(|h| !on_chord(h.x, h.y));
        // No notes stand between the clef and the key signature.
        heads.retain(|h| !key_signs.iter().any(|k| k.staff == h.staff && h.x < k.x));
        without_unread_keys(&mut heads, &key_signs, views, &systems);
        let written = views.iter().any(|v| v.written);
        without_text_lines(&mut heads, &known.barlines, &clefs, written);
        without_written_lyrics(&mut heads, views, &systems);
        without_written_meter(&mut heads, views, &systems, &known.barlines);
        // What is left of the heads on a pale mark is better than it, see `heads_on_staff`.
        let mark_on = |d: &Dynamic| heads.iter().any(|h| d.contains(h.x, h.y));
        known.dynamics.retain(|d| !d.can_be_notes() || !mark_on(d));
        // Those that were removed or changed by hand stay away.
        doubtful.retain(|r| {
            let changed = known.rests.iter().any(|m| m.manual && m.contains(r.x, r.y));
            !changed && !corrections::is_removed(&by_hand.rests, (r.x, r.y), staves[r.staff].spacing_at(r.x))
        });
        known.rests.append(&mut doubtful);
        if !self.first_rests.is_empty() {
            let mut first = self.first_rests.clone();
            // Their staff can have another number since a correction.
            first.retain(|r| {
                !heads.iter().any(|h| r.contains(h.x, h.y))
                    && !corrections::is_removed(&by_hand.rests, (r.x, r.y), r.half_height)
            });
            add_first(&first, &known.barlines, views, &mut known.rests);
        }
        if !old {
            confirm_small(&mut known.rests, &heads, &systems, staves);
        }
        doubtful = known.rests.extract_if(.., |r| r.doubtful).collect();
        // Where the music of each staff begins
        let mut starts: Vec<f32> = clefs.iter().map(|c| c.end).collect();
        for sign in &key_signs {
            starts[sign.staff] = starts[sign.staff].max(sign.view[2]);
        }
        if !old {
            let empty = rests_in_empty_measures(views, &known.barlines, &starts, &heads, &known.rests);
            let is_empty = |i: usize, m: usize| {
                let mut rests = known.rests.iter().chain(&empty);
                !rests.any(|r| r.staff == i && r.measure == m)
            };
            let mut torn = wholes_in_empty_measures(views, &heads, &known, &starts, is_empty);
            torn.retain(|h| !on_chord(h.x, h.y) && !known.dynamics.iter().any(|d| d.contains(h.x, h.y)));
            // The loops of a "pp" in an otherwise empty measure look like one, too.
            if !torn.is_empty() {
                let taken = areas_of_symbols(views, &heads, &known);
                let own: BTreeSet<usize> = torn.iter().map(|h| h.staff).collect();
                let inside = own.iter().flat_map(|&i| detect_inside(&views[i], i, &taken[i], true));
                for d in inside.filter(|d| d.mark.len() > 1) {
                    let count = torn.len();
                    torn.retain(|h| h.staff != d.staff || !d.contains(h.x, h.y));
                    if torn.len() < count && !known.dynamics.iter().any(|o| o.contains(d.x, d.y)) {
                        known.dynamics.push(d);
                    }
                }
            }
            heads.extend(torn);
            let graces = slashed_graces(views, &heads, &known);
            heads.extend(graces);
        }
        settle(&mut heads, views);
        corrections::notes(&mut heads, &by_hand.notes, views, &known.barlines);
        let arpeggios = if old {
            Vec::new()
        } else {
            let mut own = detect_arpeggios(views, &heads, &signs, &known.rests);
            own.extend(detect_chord_brackets(views, &heads));
            own
        };
        // Pieces of these lines look like dots, flags and rests.
        let erased: Vec<CleanStaff> = if arpeggios.is_empty() {
            Vec::new()
        } else {
            let one = |(i, view): (usize, &CleanStaff)| {
                let edge = 0.1 * view.spacing;
                let own = arpeggios.iter().filter(|a| a.0.staff == i).map(|a| a.1);
                let own: Vec<[f32; 4]> = own
                    .map(|[left, top, right, bottom]| [left - edge, top - edge, right + edge, bottom + edge])
                    .collect();
                if own.is_empty() {
                    view.clone()
                } else {
                    view.without(&own)
                }
            };
            views.iter().enumerate().map(one).collect()
        };
        let printed_views = views;
        let views: &[CleanStaff] = if erased.is_empty() { views } else { &erased };
        let on_arpeggio = |r: &Rest| arpeggios.iter().any(|a| a.0.contains(r.x, r.y));
        known.rests.retain(|r| r.manual || !on_arpeggio(r));
        without_dashes(&mut known.rests, &heads, views);
        // On pages written by hand, those far from the staff are ties or letters.
        let far = |r: &Rest| views[r.staff].written && r.step.abs() >= 8 && !r.manual;
        known.rests.retain(|r| !far(r));
        without_written_heads(views, &mut signs, &heads);
        without_chords(&mut signs, &heads);
        move_to_heads(views, &mut signs, &heads);
        if !old {
            complete_at_graces(views, &mut signs, &heads);
            without_sign_stems(&mut heads, &signs, views);
        }
        add_expected(&heads, views, &known.barlines, &mut signs, old);
        if !old {
            add_in_chords(&mut heads, views, &mut signs);
        }
        join_flats(&mut signs, views);
        add_double_sharps(&heads, views, &mut signs);
        let reach = |a: &Accidental| 0.45 * staves[a.staff].spacing_at(a.x);
        signs.retain(|a| a.manual || !corrections::is_removed(&by_hand.accidentals, (a.x, a.y), reach(a)));
        known.accidentals = assign_accidentals(&mut heads, signs, views);
        without_signs(&mut known.rests, &known.accidentals);
        known.accidentals.extend(key_signs.iter().copied());
        known.accidentals.extend(new_keys.iter().copied());
        if !old {
            let mut small = rests_of_small_voices(views, &heads, &known);
            small.retain(|r| {
                let reach = staves[r.staff].spacing_at(r.x);
                !corrections::is_removed(&by_hand.rests, (r.x, r.y), reach)
            });
            let is_rest = |d: &Dynamic| d.mark == BREATH && small.iter().any(|r| r.contains(d.x, d.y));
            known.dynamics.retain(|d| !is_rest(d));
            known.rests.extend(small);
        }
        detect_durations(views, &mut known, &mut heads);
        cross_staves(views, &mut systems, !by_hand.joints.is_empty(), &mut known, &mut heads);
        mark_brackets(views, &mut heads);
        mark_graces(views, &mut heads, &known.accidentals, old);
        groups_between(views, &systems, &known.barlines, &known.rests, old, &mut heads);
        first_notes_beside(views, &systems, &known.rests, &mut heads);
        if !views.iter().any(|v| v.written) {
            cache.inside.resize_with(views.len(), Memo::default);
            let taken = areas_of_symbols(views, &heads, &known);
            let staves_with = cache.inside.iter_mut().zip(taken).enumerate();
            let inside = staves_with.map(|(i, (memo, taken))| memo.get(taken, |t| detect_inside(&views[i], i, t, old)));
            let mut inside: Vec<Dynamic> = inside.flatten().collect();
            inside.retain(|d| {
                let reach = staves[d.staff].spacing_at(d.x);
                let is_new = !known
                    .dynamics
                    .iter()
                    .any(|o| o.contains(d.x, d.y) || d.contains(o.x, o.y));
                is_new
                    && !is_flag(d, &heads, &views[d.staff])
                    && !corrections::is_removed(&by_hand.dynamics, (d.x, d.y), reach)
            });
            known.dynamics.extend(inside);
            known
                .dynamics
                .sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
        }
        let printed = known.meter.as_ref().map(|m| Printed {
            length: m.length(),
            certain: by_hand.meter.is_some(),
        });
        let lengths: Vec<LocalLength> = known
            .meter_changes
            .iter()
            .map(|c| LocalLength::new(c, printed))
            .collect();
        let mut doubtful = free_doubtful(doubtful, &heads, &known, views);
        doubtful.retain(|r| !on_arpeggio(r));
        dots_of_rests(views, &known, &heads, &mut doubtful);
        confirm_above_small_notes(&mut doubtful, &heads, views);
        confirm_below_notes(&mut doubtful, &heads, views);
        let mut late = doubtful;
        if !old {
            // Doubtful small ones are mostly letters.
            let own = late.iter().filter(|r| !r.cue);
            let rests: Vec<Rest> = known.rests.iter().chain(own).cloned().collect();
            late.extend(rests_in_empty_measures(views, &known.barlines, &starts, &heads, &rests));
        }
        late.retain(|r| {
            let reach = staves[r.staff].spacing_at(r.x);
            !corrections::is_removed(&by_hand.rests, (r.x, r.y), reach)
        });
        known.rests.extend(late);
        let tremolos = if old {
            Vec::new()
        } else {
            detect_tremolos(views, &mut heads)
        };
        let rhythm = check_rhythm(
            staves,
            &systems,
            &known.barlines,
            &mut heads,
            &mut known.rests,
            printed,
            lengths,
        );
        join_beams(views, &known.barlines, old, &mut heads);
        end_stems_at_letters(&mut heads, views);
        known.rests.retain(|r| !r.doubtful);
        known
            .rests
            .sort_by(|a, b| a.staff.cmp(&b.staff).then(a.x.total_cmp(&b.x)));
        let mut hairpins = cache.hairpins.get(old, |&old| detect_hairpins(all_views(), old));
        assign_hairpins(&mut hairpins, views, &systems);
        corrections::hairpins(&mut hairpins, &by_hand.hairpins, views);
        let input = (systems.clone(), clefs.clone());
        let mut octaves = cache.octaves.get(input, |(systems, clefs)| {
            detect_octaves(&self.level, printed_views, systems, clefs)
        });
        corrections::octaves(&mut octaves, &by_hand.octaves, views);
        known.articulations = detect_articulations(views, &self.level, &heads, &known);
        // Pieces of the lines of hairpins are no tenuto lines.
        let inside = |a: &Articulation, h: &Hairpin| {
            let (s, y) = (staves[a.staff].spacing_at(a.x), (h.from.1 + h.to.1) / 2.0);
            let beside = (a.x - h.from.0).min(h.to.0 - a.x) >= -0.7 * s;
            beside && (a.y - y).abs() <= h.opening / 2.0 + 0.2 * s
        };
        // Neither are dashes of octave lines, and their 8 is no wedge.
        let dash = |a: &Articulation, o: &OctaveLine| {
            let s = staves[a.staff].spacing_at(a.x);
            let near = (a.y - o.middle().1).abs() < (o.from.1 - o.to.1).abs() / 2.0 + 0.4 * s;
            let number = (o.from.0..o.from.0 + 1.5 * s).contains(&a.x) && (a.y - o.from.1).abs() < 2.0 * s;
            number || near && (o.from.0..o.to.0 + 0.2 * s).contains(&a.x)
        };
        let found = &mut known.articulations;
        found.retain(|a| a.kind == ArticulationKind::Fermata || !octaves.iter().any(|o| dash(a, o)));
        // The ends of a wavy line look like small wedges.
        let end = |a: &Articulation, w: &Articulation| {
            let (dx, dy) = ((a.x - w.x).abs(), (a.y - w.y).abs());
            a.staff == w.staff && dx < 2.0 * w.half_width && dy < w.half_height + 2.0 * a.half_height
        };
        found.retain(|a| !arpeggios.iter().any(|w| end(a, &w.0)));
        found.extend(arpeggios.iter().map(|a| a.0));
        // Their strokes and letters can look like other marks.
        let mut ornaments = detect_trills(views, &heads);
        ornaments.retain(|t| {
            let mut marks = known.dynamics.iter();
            !marks.any(|d| d.contains(t.x, t.y) || t.contains(d.x, d.y))
        });
        ornaments.extend(tremolos);
        found.retain(|a| !ornaments.iter().any(|o| o.contains(a.x, a.y)));
        found.extend(ornaments);
        found.retain(|a| !a.kind.is_articulation() || !hairpins.iter().any(|h| inside(a, h)));
        let marks = &mut known.articulations;
        corrections::articulations(marks, &by_hand.articulations, views, &heads, &known.rests);
        let (mut curves, mut open_curves) = detect_curves(views, &systems, &heads, &known, &hairpins, &rhythm);
        if !old {
            without_arcs(&mut known, &curves, staves);
        }
        without_tips(&mut known.articulations, &curves, staves);
        corrections::curves(&mut curves, &by_hand.curves, views, &systems, &heads);
        let text = &*cache
            .text
            .get_or_insert_with(|| read_text(&self.level, views, &systems, &heads, &known, &curves, &labels));
        corrections::chords(&mut chords, &by_hand.chords, views);
        let mut lyrics = assign_lyrics(text, views, &systems, &heads, &curves, &by_hand.lyrics);
        find_extenders(&self.level, &mut lyrics, staves, &heads);
        // The bow of a letter is no slur.
        let on_letters = |points: &[(f32, f32)]| {
            let mut certain = lyrics.iter().filter(|l| !l.added && l.is_certain());
            certain.any(|l| is_inside(points, (l.x, l.y), (l.half_width, l.half_height)))
        };
        curves.retain(|c| c.manual || c.kind == CurveKind::Tie || !c.parts.iter().any(|p| on_letters(p)));
        open_curves.retain(|c| !on_letters(&c.points));
        // The top of a letter is no staccato dot, and a short syllable is no "tr".
        let in_text = |a: &Articulation, l: &Syllable| {
            let (dx, dy) = ((a.x - l.x).abs(), (a.y - l.y).abs());
            let certain = l.is_certain() || a.kind == ArticulationKind::Trill;
            !l.added && certain && dx < l.half_width && dy < l.half_height
        };
        known.articulations.retain(|a| {
            let small = a.kind.is_articulation() || a.kind == ArticulationKind::Trill;
            a.manual || !small || !lyrics.iter().any(|l| in_text(a, l))
        });
        let marks = &known.articulations;
        let mut trill_lines = detect_trill_lines(views, &systems, &heads, marks);
        corrections::trill_lines(&mut trill_lines, &by_hand.trill_lines, views, &heads, marks);
        let mut page = Page {
            rhythm,
            curves,
            open_curves,
            hairpins,
            octaves,
            articulations: known.articulations,
            staves: staves.clone(),
            barlines: known.barlines,
            dynamics: known.dynamics,
            accidentals: known.accidentals,
            rests: known.rests,
            heads,
            systems,
            clefs,
            clef_changes: known.clef_changes,
            keys,
            key_changes,
            endings: repeats.endings,
            jumps: repeats.jumps,
            meter: known.meter,
            meter_changes: known.meter_changes,
            titles: by_hand.titles.clone(),
            lyrics,
            chords,
            directions: Vec::new(),
            texts: Vec::new(),
            fingerings: Vec::new(),
            pedal_lines: repeats.pedal_lines,
            trill_lines,
        };
        let directions = cache.directions.get_or_insert_with(|| {
            let mut found = detect_directions(&self.level, views, &page, cache.paper.take());
            found.extend(detect_glissandos(&self.level, views, &page.heads));
            found
        });
        page.directions = directions.clone();
        without_letters(&mut page.open_curves, directions, &page.staves);
        let mut words = pedals_in_words(&mut page.directions);
        words.retain(|d| {
            let reach = page.staves[d.staff].spacing_at(d.x);
            !corrections::is_removed(&by_hand.dynamics, (d.x, d.y), reach)
        });
        page.dynamics.extend(words);
        let hooks = hooks_before_simile(&repeats.pedal_hooks, directions, &page.staves);
        page.pedal_lines.extend(hooks);
        page.pedal_lines.sort_by_key(|l| l.staff);
        corrections::pedal_lines(&mut page.pedal_lines, &by_hand.pedal_lines, views);
        without_terms(&mut page.lyrics, directions, &page.staves);
        without_marks(&mut page.chords, directions);
        let digits = cache
            .digits
            .get_or_insert_with(|| detect_digits(&self.level, printed_views, &page));
        page.fingerings = assign_digits(digits, &page.heads, &page.staves);
        // The tip of a "1" or "4" looks like a small wedge, and the digits of a chord like an arpeggio.
        let digits = &page.fingerings;
        let is_digit = |a: &Articulation| digits.iter().any(|f| f.contains(a.x, a.y) || a.contains(f.x, f.y));
        page.articulations.retain(|a| a.manual || !is_digit(a));
        let known = Known {
            dynamics: page.dynamics.clone(),
            accidentals: page.accidentals.clone(),
            rests: page.rests.clone(),
            fingerings: page.fingerings.clone(),
            old,
            ..Known::default()
        };
        let mut dots = dots_at_fingerings(views, &page.heads, &page.articulations, &known);
        dots.retain(|a| {
            let reach = 0.7 * page.staves[a.staff].spacing_at(a.x);
            !corrections::is_removed(&by_hand.articulations, (a.x, a.y), reach)
        });
        page.articulations.extend(dots);
        corrections::fingerings(&mut page.fingerings, &by_hand.fingerings, views, &page.heads);
        corrections::directions(&mut page.directions, &by_hand.directions, views);
        let times = page.heads.iter().map(|h| (h.staff, h.x));
        let times: Vec<(usize, f32)> = times.chain(page.rests.iter().map(|r| (r.staff, r.x))).collect();
        let at = |staff: usize, place: (f32, f32)| staff_of_mark(staff, place, &page.staves, &page.systems, &times);
        for d in page
            .dynamics
            .iter_mut()
            .filter(|d| d.mark != BREATH && !is_pedal(&d.mark))
        {
            d.staff = at(d.staff, (d.x, d.y));
        }
        for d in &mut page.directions {
            d.staff = at(d.staff, (d.start(&page.staves), d.y));
        }
        // Only the same pitch can be tied.
        let sounds = sounds(&page);
        let pitch = |h: usize| (sounds[h].pitch, sounds[h].alter);
        for c in page.curves.iter_mut().filter(|c| pitch(c.from) != pitch(c.to)) {
            c.kind = CurveKind::Slur;
        }
        add_written_meters(&mut page, views, &key_signs, by_hand.meter.is_none());
        // Handwriting has no fixed shapes.
        if !views.iter().any(|v| v.written) {
            let find = |systems: &Vec<System>| detect_part_names(&self.level, staves, systems);
            cache.names.get(page.systems.clone(), find);
        }
        if *by_hand == untouched {
            self.cache.known = Some(places(&page));
        }
        self.add_texts(&mut page, by_hand);
        find_dot_places(views, &mut page);
        complete(
            views,
            &page.systems,
            &page.heads,
            &page.accidentals,
            &mut page.curves,
            &mut page.open_curves,
        );
        page
    }
}

/// Time signatures written by hand at the beginning of a piece. They have to agree with the length of its measures.
fn add_written_meters(page: &mut Page, views: &[CleanStaff], keys: &[Accidental], main: bool) {
    /// The notes tell which one it is, not only its shape.
    const SCORE: f32 = 0.55;
    let taken: Vec<(usize, f32)> = {
        let rests = page.rests.iter().map(|r| (r.staff, r.x, r.y));
        let all = page.heads.iter().map(|h| (h.staff, h.x, h.y)).chain(rests);
        all.map(|(i, x, y)| (i, views[i].geometry.from_page(x, y).0)).collect()
    };
    for (staves, length) in page.rhythm.lengths() {
        let has_notes = |s: &System| page.heads.iter().any(|h| s.staves.contains(&h.staff));
        let first = |s: &System| staves.contains(&s.staves.start) && has_notes(s);
        let Some(index) = page.systems.iter().position(first) else {
            continue;
        };
        let system = &page.systems[index];
        let printed = index == 0 && (page.meter.is_some() || !main);
        let changes = page.meter_changes.iter().any(|c| c.system == index && c.measure == 0);
        if printed || changes || !system.staves.clone().all(|i| views[i].written) {
            continue;
        }
        let Some((kind, places)) = written_meter(views, system, &page.clefs, keys, &taken) else {
            continue;
        };
        let (beats, beat_type, symbol) = match kind {
            WrittenMeter::Numbers => {
                let (beats, beat_type) = usual_meter(page, length);
                (beats, beat_type, None)
            }
            WrittenMeter::Symbol(MeterSymbol::Cut) => (2, 2, Some(MeterSymbol::Cut)),
            WrittenMeter::Symbol(MeterSymbol::Common) => (4, 4, Some(MeterSymbol::Common)),
        };
        let meter = Meter {
            beats,
            beat_type,
            symbol,
            places,
            score: SCORE,
        };
        if meter.length() != length {
            continue;
        }
        if index == 0 {
            page.meter = Some(meter);
        } else {
            page.meter_changes.push(MeterChange {
                system: index,
                measure: 0,
                meter,
            });
        }
    }
    page.meter_changes.sort_by_key(|c| (c.system, c.measure));
}

/// Areas of the notes, barlines, rests and accidentals of each staff in its view: left, top, right and bottom edge
fn areas_of_symbols(views: &[CleanStaff], heads: &[NoteHead], known: &Known) -> Vec<Vec<[f32; 4]>> {
    let mut out = vec![Vec::new(); views.len()];
    for h in heads {
        let (s, (x, y)) = (views[h.staff].spacing, h.view);
        out[h.staff].push([x - 0.78 * s, y - 0.55 * s, x + 0.78 * s, y + 0.55 * s]);
        if let Some((u, v)) = h.tip {
            out[h.staff].push([u - 0.15 * s, y.min(v), u + 0.15 * s, y.max(v)]);
        }
    }
    for b in &known.barlines {
        let margin = 0.05 * views[b.staff].spacing;
        out[b.staff].push([b.u0 - margin, 0.0, b.u1 + margin, f32::MAX]);
    }
    for r in &known.rests {
        let (s, (x, y)) = (views[r.staff].spacing, r.view);
        let (w, h) = (r.view_half_width, 1.5 * s);
        out[r.staff].push([x - w, y - h, x + w, y + h]);
    }
    for a in &known.accidentals {
        let view = &views[a.staff];
        let ((x, y), k) = (
            view.geometry.from_page(a.x, a.y),
            view.spacing / view.staff.spacing_at(a.x),
        );
        let (w, above, below) = (a.half_width * k, a.above * k, a.below * k);
        out[a.staff].push([x - w, y - above, x + w, y + below]);
    }
    out
}

/// Drops whole and half rests that are the middle of a tie or slur outside the staff, or the place where a long slur
/// crosses a line.
fn without_arcs(known: &mut Known, curves: &[Curve], staves: &[Staff]) {
    let on_curve = |r: &Rest| {
        let s = staves[r.staff].spacing_at(r.x);
        let passes = |part: &Vec<(f32, f32)>| {
            let longer = part.iter().any(|p| p.0 < r.x - 0.5 * s) && part.iter().any(|p| p.0 > r.x + 0.5 * s);
            // The rest hid this part of the curve, so that there can be no points in between.
            let around = |w: &&[(f32, f32)]| (w[0].0..=w[1].0).contains(&r.x);
            let near = |w: &[(f32, f32)]| ((w[0].1 + w[1].1) / 2.0 - r.y).abs() < 0.35 * s;
            longer && part.windows(2).find(around).is_some_and(near)
        };
        let long = |part: &&Vec<(f32, f32)>| {
            let ends = part.first().zip(part.last());
            r.step.abs() > 4 || ends.is_some_and(|(a, b)| b.0 - a.0 > 15.0 * s)
        };
        let mut parts = curves.iter().flat_map(|c| &c.parts).filter(long);
        r.value <= 2 && !r.manual && parts.any(passes)
    };
    while let Some(k) = known.rests.iter().position(on_curve) {
        known.rests.remove(k);
        known.articulations.retain(|a| a.rest != Some(k));
        for a in &mut known.articulations {
            a.rest = a.rest.map(|i| if i > k { i - 1 } else { i });
        }
    }
}

/// Text written into an empty staff can look like whole notes. Such a staff has no clef, no barline and no stem.
/// `written`: letters written by hand have stems as well.
fn without_text_lines(heads: &mut Vec<NoteHead>, barlines: &[Barline], clefs: &[Clef], written: bool) {
    let empty = |i: usize| {
        clefs[i].score == 0.0
            && !barlines.iter().any(|b| b.staff == i)
            && (written || !heads.iter().any(|h| h.staff == i && h.stem.is_some()))
    };
    let empty: Vec<bool> = (0..clefs.len()).map(empty).collect();
    // A page or a cut-out without any barline is left as it is.
    if !barlines.is_empty() {
        heads.retain(|h| !empty[h.staff]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accidentals::AccidentalKind;
    use crate::drawing::{Drawing, SPACING};
    use crate::glyphs;
    use crate::signatures::ClefKind;

    /// So far from both staves that the views of both of them end in the middle of it
    #[test]
    fn mark_between_distant_staves() {
        let (mut upper, lower) = (Drawing::staff(), Drawing::staff());
        let y = upper.y(-4) + 7.6 * SPACING;
        upper.letter(&crate::glyphs::F, (700.0, y));
        let below = 17 * SPACING as u32;
        let image = GrayImage::from_fn(1400, 600 + below, |x, y| {
            let at = |page: &Drawing, y: u32| page.image().get_pixel_checked(x, y).map_or(255, |p| p.0[0]);
            image::Luma([at(&upper, y).min(at(&lower, y.wrapping_sub(below)))])
        });
        let found = Recognizer::new(&image).run(&Corrections::default()).dynamics;
        // It is closer to the lower one.
        assert_eq!(
            found.iter().map(|d| (d.mark.as_str(), d.staff)).collect::<Vec<_>>(),
            [("f", 1)]
        );
    }

    /// Clapping is printed smaller, on a line of its own below the staff.
    #[test]
    fn clapping_on_a_single_line() {
        const STEP: i32 = -20;
        const SMALL: f32 = 0.75;
        let mut page = Drawing::staff();
        let (middle, s) = (page.y(STEP), SMALL * SPACING);
        page.line((40.0, middle), (1360.0, middle), 2.0);
        for x in [40.0, 370.0, 700.0, 1030.0, 1360.0] {
            page.line((x, page.y(4)), (x, page.y(-4)), 3.0);
            page.line((x, middle - 2.0 * s), (x, middle + 2.0 * s), 3.0);
        }
        page.line((40.0, page.y(4)), (40.0, middle), 3.0);
        page.symbol((glyphs::COMMON.0, &glyphs::COMMON.1), 140.0, 0, 1.0);
        for x in (0..4)
            .flat_map(|m| (0..4).map(move |k| (120 + 330 * m + 70 * k) as f32))
            .skip(1)
        {
            page.head(x, -1, 1.0);
            page.stem(x, -1, 1.0, page.y(6));
        }
        for x in (0..4).map(|m| (120 + 330 * m) as f32) {
            for x in [x, x + 140.0] {
                page.symbol((glyphs::REST_QUARTER.0, &glyphs::REST_QUARTER.1), x, STEP, SMALL);
            }
            let arm = 0.42 * s;
            for x in [x + 70.0, x + 105.0, x + 210.0] {
                page.line((x - arm, middle - arm), (x + arm, middle + arm), 2.5);
                page.line((x - arm, middle + arm), (x + arm, middle - arm), 2.5);
                page.line((x - arm, middle + arm), (x - arm, middle + 3.4 * s), 2.0);
            }
            let beam = middle + 3.4 * s - 0.25 * s;
            page.line((x + 70.0 - arm, beam), (x + 105.0 - arm, beam), 0.5 * s);
        }
        let read = Recognizer::new(page.image()).run(&Corrections::default());
        assert_eq!(read.staves.iter().map(|s| s.single).collect::<Vec<_>>(), [false, true]);
        assert_eq!(read.systems.len(), 1);
        assert_eq!(read.clefs[1].kind, ClefKind::Percussion);
        // The line has no time signature.
        assert!(read.meter.as_ref().is_some_and(|m| m.score > 0.6));
        let own: Vec<_> = read.heads.iter().filter(|h| h.staff == 1).collect();
        assert!(own.iter().all(|h| h.cross && h.step == 0));
        let mut values: Vec<(u32, u32)> = own.iter().map(|h| (h.x as u32, h.value)).collect();
        values.sort_unstable();
        let values: Vec<u32> = values.into_iter().map(|v| v.1).collect();
        assert_eq!(values, [8, 8, 4].repeat(4));
        assert_eq!(read.rests.iter().filter(|r| r.staff == 1).count(), 8);
        let xml = crate::to_musicxml(&read);
        let count = |tag: &str| xml.matches(tag).count();
        assert_eq!(count("<unpitched><display-step>E</display-step><display-octave>4"), 12);
        assert_eq!(count("<pitch>"), 15);
        assert_eq!(count("<sign>percussion</sign>"), 1);
        assert_eq!(count("<staff-lines>1</staff-lines>"), 1);
    }

    /// Chords with one stem each, whose heads have white pores in the second reading
    #[test]
    fn heads_of_a_worn_copy() {
        let mut page = Drawing::staff();
        let chords = [[2, -1], [1, -2], [3, -1], [0, -3], [2, -2], [4, 0], [1, -1], [3, 1]];
        for (i, steps) in chords.iter().enumerate() {
            let x = 200.0 + 130.0 * i as f32;
            for &step in steps {
                page.head(x, step, 1.0);
            }
            page.stem(x, steps[1], 1.0, page.y(steps[0]) - 3.0 * SPACING);
        }
        // Ledger lines through the holes of half notes
        for step in [-6, -8] {
            page.hollow_head(1240.0, step);
        }
        page.stem(1240.0, -6, 1.0, page.y(-14));
        let printed = chords.concat().into_iter().map(|step| (step, 4));
        let printed: Vec<(i32, u32)> = printed.chain([(-6, 2), (-8, 2)]).collect();
        let read = |image: &GrayImage| {
            let mut reader = Recognizer::new(image);
            let mut heads = reader.run(&Corrections::default()).heads;
            heads.sort_by_key(|h| (((h.x - 200.0) / 130.0).round() as i32, -h.step));
            let steps: Vec<(i32, u32)> = heads.iter().map(|h| (h.step, h.value)).collect();
            (reader.solid.is_some(), steps)
        };
        assert_eq!(read(page.image()), (false, printed.clone()));
        let mut blurred = page.worn();
        for (pixel, print) in blurred.pixels_mut().zip(page.image().pixels()) {
            // Its pores are no longer white.
            if pixel != print {
                pixel[0] = 110;
            }
        }
        assert_eq!(read(&page.worn()), (true, printed.clone()));
        assert_eq!(read(&blurred), (true, printed));
    }

    /// Dotted stems are the sign of a worn copy, even if its heads are black all over. Pale ones are not.
    #[test]
    fn broken_stems_of_a_worn_copy() {
        let read = |gap: u32, gray: u8| {
            let mut page = Drawing::staff();
            let xs: Vec<f32> = (0..12).map(|i| 200.0 + 80.0 * i as f32).collect();
            page.pale(gray, |page| {
                for &x in &xs {
                    page.stem(x, -1, 1.0, page.y(-1) - 3.5 * SPACING);
                }
            });
            let mut image = page.image().clone();
            let (top, bottom) = (page.y(-1) as u32 - 4 * SPACING as u32, page.y(-1) as u32);
            for &x in &xs {
                let stem = (x + 0.55 * SPACING) as u32;
                for y in (top..bottom).filter(|y| y % 6 < gap) {
                    (stem - 3..=stem + 3).for_each(|x| image.put_pixel(x, y, image::Luma([255])));
                }
            }
            let mut heads = Drawing::staff();
            xs.iter().for_each(|&x| heads.head(x, -1, 1.0));
            for (pixel, head) in image.pixels_mut().zip(heads.image().pixels()) {
                pixel[0] = pixel[0].min(head[0]);
            }
            let mut reader = Recognizer::new(&image);
            let heads = reader.run(&Corrections::default()).heads;
            assert_eq!(heads.len(), xs.len());
            (reader.broken, reader.solid.is_some())
        };
        assert_eq!(read(2, 0), (true, false));
        assert_eq!(read(0, 0), (false, false));
        assert_eq!(read(0, 120), (false, false));
    }

    /// Small gaps at the rims of the heads, as in a small scan, are no pores.
    #[test]
    fn gaps_at_the_rims_are_no_pores() {
        let mut page = Drawing::staff();
        let places: Vec<(f32, i32)> = (0..12).map(|i| (200.0 + 80.0 * i as f32, [1, -1, 2][i % 3])).collect();
        for &(x, step) in &places {
            page.head(x, step, 1.0);
            page.stem(x, step, 1.0, page.y(step) - 3.5 * SPACING);
        }
        let mut image = page.image().clone();
        for &(x, step) in &places {
            for (u, v) in [(-10.0, 1.0), (-9.0, 4.0), (8.0, -5.0)] {
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    image.put_pixel((x + u) as u32 + dx, (page.y(step) + v) as u32 + dy, image::Luma([255]));
                }
            }
        }
        let mut reader = Recognizer::new(&image);
        let heads = reader.run(&Corrections::default()).heads;
        assert_eq!(heads.len(), places.len());
        assert!(reader.solid.is_none());
    }

    /// Their holes are hardly wider than pores, but longer.
    #[test]
    fn narrow_half_notes_of_a_worn_copy() {
        let mut page = Drawing::staff();
        let steps = [1, -1, 2, 1, -2, 3, 0, 1, -1, 2, 3, 1, 0, 2, -1, 1];
        let x = |i: usize| 200.0 + 65.0 * i as f32;
        for (i, &step) in steps.iter().enumerate() {
            page.head(x(i), step, 1.0);
            page.stem(x(i), step, 1.0, page.y(step) - 3.5 * SPACING);
        }
        let halves = [3, 5, 7, 11];
        let mut image = page.worn();
        for (px, py, pixel) in image.enumerate_pixels_mut() {
            let (sin, cos) = 27f32.to_radians().sin_cos();
            let inside = halves.iter().any(|&i| {
                let (u, v) = (px as f32 - x(i), py as f32 - page.y(steps[i]));
                ((u * cos - v * sin) / 9.0).hypot((u * sin + v * cos) / 2.5) < 1.0
            });
            if inside {
                pixel[0] = 255;
            }
        }
        let mut reader = Recognizer::new(&image);
        let mut heads = reader.run(&Corrections::default()).heads;
        heads.sort_by(|a, b| a.x.total_cmp(&b.x));
        let hollow = |h: &NoteHead| h.kind[0].value == HeadKind::Hollow;
        assert!(reader.solid.is_some());
        assert_eq!(heads.len(), steps.len());
        assert_eq!(
            (0..steps.len()).filter(|&i| hollow(&heads[i])).collect::<Vec<_>>(),
            halves
        );
    }

    #[test]
    fn small_staves_do_not_make_a_small_photo() {
        let page = Drawing::staff();
        let all = |usual: usize, small: usize| {
            let usual = (0..usual).flat_map(|_| page.views());
            usual
                .chain((0..small).flat_map(|_| page.small_views()))
                .collect::<Vec<_>>()
        };
        assert!(may_have_pores(&all(2, 1)));
        assert!(!may_have_pores(&all(1, 2)));
    }

    /// In some fonts, the stems of the digits of 4/4 touch each other.
    #[test]
    fn stems_of_a_time_signature_are_no_barline() {
        // A thick one looks like the end of the piece.
        for width in [0.22, 0.3] {
            let mut page = Drawing::staff();
            page.symbol((glyphs::CLEF_G.0, &glyphs::CLEF_G.1), 90.0, -2, 1.0);
            for step in [4, 0] {
                let (top, bar, foot) = (page.y(step), page.y(step) + 1.35 * SPACING, page.y(step - 4));
                let (x, left) = (190.0, 190.0 - 0.9 * SPACING);
                page.line((x, top), (x, foot), width * SPACING);
                page.line((x, top), (left, bar), 2.0);
                page.line((left, bar), (x + 0.4 * SPACING, bar), 3.0);
            }
            page.line((700.0, page.y(4)), (700.0, page.y(-4)), 4.0);
            let read = recognize(page.image());
            assert_eq!(read.meter.map(|m| (m.beats, m.beat_type)), Some((4, 4)));
            let bars: Vec<i32> = read.barlines.iter().map(|b| (b.x / 10.0).round() as i32).collect();
            assert_eq!(bars, [70]);
        }
    }

    /// The gaps between the lines and dots of a repeat are hardly larger than pores.
    #[test]
    fn repeats_of_a_worn_copy_stay_as_they_are() {
        let mut page = Drawing::staff();
        for x in (0..12).map(|i| 200.0 + 80.0 * i as f32) {
            page.head(x, 1, 1.0);
            page.stem(x, 1, 1.0, page.y(8));
        }
        let x = 1300.0;
        page.line((x, page.y(4)), (x, page.y(-4)), 3.0);
        page.line((x + 9.0, page.y(4)), (x + 9.0, page.y(-4)), 9.0);
        for step in [1, -1] {
            page.line((x - 8.0, page.y(step)), (x - 8.0, page.y(step)), 8.0);
        }
        let mut reader = Recognizer::new(&page.worn());
        let bars = reader.run(&Corrections::default()).barlines;
        let solid = reader.solid.as_ref().unwrap();
        // Between the dots and the lines
        let (x, y) = (x as u32, page.y(2) as u32..page.y(-2) as u32);
        let all = || y.clone().flat_map(|y| (x - 12..x + 14).map(move |x| (x, y)));
        assert!(all().all(|(x, y)| solid.get_pixel(x, y) == reader.level.get_pixel(x, y)));
        let kinds: Vec<BarlineKind> = bars.iter().map(|b| b.kind).collect();
        assert_eq!(kinds, [BarlineKind::RepeatEnd]);
    }

    /// The gaps between the strokes of a sign are hardly larger than pores.
    #[test]
    fn signs_of_a_worn_copy_stay_as_they_are() {
        let mut page = Drawing::staff();
        let xs = (0..12).map(|i| 200.0 + 80.0 * i as f32);
        for x in xs {
            page.head(x, 1, 1.0);
            page.stem(x, 1, 1.0, page.y(8));
        }
        let staves = find_staves(page.image(), &page.level());
        let level = level(&page.worn(), Binarization::Auto);
        let views = clean_staves(&level, &staves);
        let found = [crate::heads::detect_heads(&views, &Known::default())];
        let sign = Accidental {
            staff: 0,
            step: 1,
            kind: AccidentalKind::Sharp,
            x: 200.0,
            y: page.y(1),
            half_width: 0.5 * SPACING,
            above: 0.5 * SPACING,
            below: 0.5 * SPACING,
            view: [0.0; 4],
            score: 1.0,
            manual: false,
        };
        let solid = without_pores(&level, &staves, &views, &found, &[sign]).unwrap();
        let same = |x: f32| {
            let near = |c: f32| (c - 0.3 * SPACING) as u32..(c + 0.3 * SPACING) as u32;
            near(page.y(1)).all(|v| near(x).all(|u| level.get_pixel(u, v) == solid.get_pixel(u, v)))
        };
        assert!(same(200.0) && !same(280.0));
    }

    /// Spoken notes, whose x has serifs that nearly close the gaps between its arms
    #[test]
    fn crosses_of_a_worn_copy() {
        let mut page = Drawing::staff();
        for x in [200.0, 330.0, 460.0, 590.0, 720.0, 850.0, 980.0] {
            page.head(x, 0, 1.0);
            page.head(x, -3, 1.0);
            page.stem(x, -3, 1.0, page.y(7));
        }
        let xs = [265.0, 525.0, 785.0, 1045.0];
        for x in xs {
            let (y, arm) = (page.y(5), 0.42 * SPACING);
            page.line((x - arm, y - arm), (x + arm, y + arm), 3.0);
            page.line((x - arm, y + arm), (x + arm, y - arm), 3.0);
            for (x0, y0) in [
                (x - arm, y - arm),
                (x + arm, y - arm),
                (x - arm, y + arm),
                (x + arm, y + arm),
            ] {
                page.line((x0 - 3.0, y0), (x0 + 3.0, y0), 5.0);
            }
            page.line((x + arm, y - arm), (x + arm, y - 3.4 * SPACING), 2.0);
        }
        let read = |image: &GrayImage| {
            let mut reader = Recognizer::new(image);
            let heads = reader.run(&Corrections::default()).heads;
            let crosses = heads.iter().filter(|h| h.cross).map(|h| h.step).collect();
            (reader.solid.is_some(), crosses)
        };
        assert_eq!(read(page.image()), (false, vec![5; xs.len()]));
        assert_eq!(read(&page.worn()), (true, vec![5; xs.len()]));
    }
}

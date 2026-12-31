//! Recognition for the browser: gray pixels and corrections in, JSON out. See `web/worker.js` for the calling side.

mod edits;

use image::GrayImage;
use omr_core::{
    AccidentalKind, ArticulationKind, BarlineKind, Clef, ClefKind, Corrections, CurveKind, Cut, Fit, Grace,
    HairpinKind, HeadKind, MeterSymbol, Page, Recognizer, Sheets, Staff, StemDirection, TextLine, chord_places,
    confidence, cut, document_to_musicxml, find_sheets, harmony, instruments, is_german, read_prose, second_half,
    sounds, to_musicxml, turned, turns,
};
use serde_json::{Value, json};
use std::cell::RefCell;

// The names of the exports must not collide with functions of the C library such as `open`.
thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// The open page and its number.
    static PAGE: RefCell<(usize, Option<Recognizer>)> = const { RefCell::new((0, None)) };
    /// The one that is open while another page is read.
    static ASIDE: RefCell<(usize, Option<Recognizer>)> = const { RefCell::new((0, None)) };
    /// Last result of each page, for the whole document.
    static PAGES: RefCell<Vec<Option<Page>>> = const { RefCell::new(Vec::new()) };
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// What was found on the last image, and its size.
    static SHEETS: RefCell<(Sheets, (u32, u32))> = RefCell::default();
    /// The next page to be cut out.
    static CUT: RefCell<Option<Cut>> = const { RefCell::new(None) };
}

/// Makes room for the gray image or the corrections and returns its address.
#[unsafe(no_mangle)]
pub extern "C" fn page_input(len: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|p| {
        p.clear();
        p.resize(len, 255);
        p.as_mut_ptr()
    })
}

/// Opens the image written to [`page_input`] as page `index` of the document, turned by `turn` quarters clockwise or, if
/// that is negative, until the staves are upright. Returns the number of quarter turns.
#[unsafe(no_mangle)]
pub extern "C" fn page_open(width: u32, height: u32, turn: i32, index: usize) -> u32 {
    let Some(image) = GrayImage::from_raw(width, height, INPUT.take()) else {
        PAGE.set((index, None));
        return 0;
    };
    let turn = u32::try_from(turn).unwrap_or_else(|_| turns(&image));
    PAGE.set((index, Some(Recognizer::new(&turned(&image, turn)))));
    turn
}

/// Looks for the pages in the image written to [`page_input`], or only for the staves if they are known.
#[unsafe(no_mangle)]
pub extern "C" fn sheets_find(width: u32, height: u32, search: bool) {
    let image = GrayImage::from_raw(width, height, INPUT.take()).unwrap_or_default();
    let sheets = match search {
        _ if width.min(height) == 0 => Sheets::default(),
        true => find_sheets(&image),
        false => Sheets::whole(&image),
    };
    SHEETS.set((sheets, (width, height)));
}

/// How to cut the pages out of the original, which has the given size: writes a JSON list of [`Cut`] and returns its length.
/// The JSON at [`page_input`] is a list of the corners of the pages, or `null` for those that [`sheets_find`] has found. An
/// empty list means the whole image.
#[unsafe(no_mangle)]
pub extern "C" fn sheets_cuts(width: u32, height: u32) -> usize {
    let by_hand: Option<Vec<[(f32, f32); 4]>> = serde_json::from_slice(&INPUT.take()).unwrap_or_default();
    let original = (width, height);
    let cuts = SHEETS.with_borrow(|(sheets, searched)| match by_hand {
        None => sheets.cuts(original, *searched),
        Some(pages) if pages.is_empty() => vec![Cut::new(None, original, &sheets.staves, *searched)],
        Some(pages) => {
            let cut = |page| Cut::new(Some(page), original, &sheets.staves, *searched);
            pages.into_iter().map(cut).collect()
        }
    });
    keep(serde_json::to_vec(&cuts).unwrap_or_default())
}

/// Takes the [`Cut`] at [`page_input`] for the next call of [`sheet_cut`].
#[unsafe(no_mangle)]
pub extern "C" fn sheet_open() {
    CUT.set(serde_json::from_slice(&INPUT.take()).ok());
}

/// Cuts the page out of the part of the original at [`page_input`], which has four values for each pixel, and returns the
/// length of the result.
#[unsafe(no_mangle)]
pub extern "C" fn sheet_cut() -> usize {
    let pixels = INPUT.take();
    let page = CUT
        .take()
        .filter(|c| pixels.len() == 4 * c.drawn.0 as usize * c.drawn.1 as usize);
    keep(page.map_or(Vec::new(), |c| cut::<4>(&pixels, c.drawn.0, &c.corners, c.size)))
}

/// Puts the open page aside to read another one, or goes back to it.
#[unsafe(no_mangle)]
pub extern "C" fn page_aside(back: bool) {
    if back {
        PAGE.set(ASIDE.take());
    } else {
        ASIDE.set(PAGE.take());
    }
}

/// Forgets all pages, because another document was opened.
#[unsafe(no_mangle)]
pub extern "C" fn document_clear() {
    PAGES.take();
}

/// Writes the pages whose numbers are at [`page_input`], a JSON list, as one MusicXML file and returns its length, or 0 if one
/// of them was not read yet.
#[unsafe(no_mangle)]
pub extern "C" fn document_run() -> usize {
    let order: Vec<usize> = serde_json::from_slice(&INPUT.take()).unwrap_or_default();
    let xml = PAGES.with_borrow(|pages| {
        let all: Option<Vec<&Page>> = order.iter().map(|&i| pages.get(i)?.as_ref()).collect();
        all.map_or(String::new(), |all| document_to_musicxml(&all))
    });
    keep(xml)
}

/// Several workers read the pages of a document at the same time, and one of them puts them together: writes page `index`
/// so that [`page_load`] understands it and returns its length, or 0 if it was not read.
#[unsafe(no_mangle)]
pub extern "C" fn page_save(index: usize) -> usize {
    let saved = PAGES.with_borrow(|pages| {
        let page = pages.get(index)?.as_ref()?;
        postcard::to_allocvec(page).ok()
    });
    keep(saved.unwrap_or_default())
}

/// Takes over page `index` as another worker has saved it, from [`page_input`]. Returns whether that worked.
#[unsafe(no_mangle)]
pub extern "C" fn page_load(index: usize) -> bool {
    let page = postcard::from_bytes(&INPUT.take()).ok();
    let read = page.is_some();
    set_page(index, page);
    read
}

fn set_page(index: usize, page: Option<Page>) {
    PAGES.with_borrow_mut(|pages| {
        pages.resize_with(pages.len().max(index + 1), || None);
        pages[index] = page;
    });
}

fn keep(result: impl Into<Vec<u8>>) -> usize {
    RESULT.with_borrow_mut(|r| {
        *r = result.into();
        r.len()
    })
}

/// Reads the text of the open page that is not sung, after [`page_run`] with the same corrections, which are at
/// [`page_input`] once more. Returns the length of the JSON of the whole page at [`page_result`].
#[unsafe(no_mangle)]
pub extern "C" fn page_texts() -> usize {
    let by_hand = edits::corrections(serde_json::from_slice(&INPUT.take()).unwrap_or_default());
    let index = PAGE.with_borrow(|p| p.0);
    let page = PAGES.with_borrow_mut(|pages| pages.get_mut(index).and_then(Option::take));
    let json = PAGE.with_borrow_mut(|(_, open)| {
        let (mut page, open) = page.zip(open.as_mut())?;
        open.read_texts(&mut page, &by_hand);
        let json = to_json(&page);
        set_page(index, Some(page));
        Some(json)
    });
    keep(json.unwrap_or_else(|| json!({"error": "the page was not read"}).to_string()))
}

/// The text can be read by another worker, because it takes a while: writes what it needs of the open page, after
/// [`page_run`], and returns its length, or 0 if the page was not read.
#[unsafe(no_mangle)]
pub extern "C" fn prose_save() -> usize {
    let index = PAGE.with_borrow(|p| p.0);
    let saved = PAGE.with_borrow(|(_, open)| {
        PAGES.with_borrow(|pages| {
            let (page, open) = (pages.get(index)?.as_ref()?, open.as_ref()?);
            let level = open.level();
            let source = (
                level.width(),
                level.height(),
                level.as_raw(),
                &page.staves,
                open.known_places(page),
            );
            postcard::to_allocvec(&source).ok()
        })
    });
    keep(saved.unwrap_or_default())
}

/// Reads the text of a page from what [`prose_save`] has written, at [`page_input`], and returns the length of the lines
/// for [`prose_load`].
#[unsafe(no_mangle)]
pub extern "C" fn prose_read() -> usize {
    type Source = (u32, u32, Vec<u8>, Vec<Staff>, Vec<[f32; 4]>);
    let lines = postcard::from_bytes::<Source>(&INPUT.take()).ok();
    let lines = lines.and_then(|(w, h, pixels, staves, known)| {
        Some(read_prose(&GrayImage::from_raw(w, h, pixels)?, &staves, &known))
    });
    keep(lines.and_then(|l| postcard::to_allocvec(&l).ok()).unwrap_or_default())
}

/// Takes over the lines of text for the open page from [`page_input`]; the next [`page_run`] adds them.
#[unsafe(no_mangle)]
pub extern "C" fn prose_load() {
    if let Ok(lines) = postcard::from_bytes::<Vec<TextLine>>(&INPUT.take()) {
        PAGE.with_borrow_mut(|(_, open)| open.iter_mut().for_each(|p| p.set_texts(lines.clone())));
    }
}

/// Recognizes the open image with the corrections written to [`page_input`], a JSON list of [`edits::Edit`], and returns
/// the length of the JSON at [`page_result`].
#[unsafe(no_mangle)]
pub extern "C" fn page_run() -> usize {
    let json = match serde_json::from_slice(&INPUT.take()) {
        Ok(list) => {
            let by_hand: Corrections = edits::corrections(list);
            let (index, page) = PAGE.with_borrow_mut(|(i, p)| (*i, p.as_mut().map(|p| p.run(&by_hand))));
            let page = page.unwrap_or_default();
            let json = to_json(&page);
            set_page(index, Some(page));
            json
        }
        Err(e) => json!({"error": format!("corrections: {e}")}).to_string(),
    };
    keep(json)
}

#[unsafe(no_mangle)]
pub extern "C" fn page_result() -> *const u8 {
    RESULT.with_borrow(|r| r.as_ptr())
}

fn round(v: f32) -> f64 {
    (v as f64 * 10.0).round() / 10.0
}

/// Lines from top to bottom as points at the same x positions.
fn staff_lines(s: &Staff) -> Value {
    let n = ((s.x1 - s.x0) / (4.0 * s.spacing_at(s.x0)).max(1.0)).ceil().max(1.0) as usize;
    let xs = (0..=n).map(|i| s.x0 + (s.x1 - s.x0) * i as f32 / n as f32);
    let xs: Vec<f32> = xs.collect();
    let line = |t: i32| -> Vec<[f64; 2]> { xs.iter().map(|&x| [round(x), round(s.y_at(t as f32, x))]).collect() };
    (-2..=2).map(line).collect()
}

fn accidental(kind: AccidentalKind) -> &'static str {
    match kind {
        AccidentalKind::Flat => "flat",
        AccidentalKind::Natural => "natural",
        AccidentalKind::Sharp => "sharp",
        AccidentalKind::DoubleSharp => "double-sharp",
        AccidentalKind::DoubleFlat => "double-flat",
    }
}

/// Letter and number of the line, counted from the bottom, with "-1" behind it if the notes sound an octave lower
fn clef_name(clef: &Clef) -> String {
    let kind = match clef.kind {
        ClefKind::G => "G",
        ClefKind::F => "F",
        ClefKind::C => "C",
        ClefKind::Percussion => "P",
    };
    let octave = if clef.octave == 0 {
        String::new()
    } else {
        clef.octave.to_string()
    };
    format!("{kind}{}{octave}", 3 + clef.step / 2)
}

pub fn to_json(page: &Page) -> String {
    let sure = confidence(page);
    let percent = |v: f32| (v * 100.0).round() as i32;
    let spacing = |staff: usize, x: f32| page.staves[staff].spacing_at(x);
    let bar = |k: BarlineKind| match k {
        BarlineKind::Single => "single",
        BarlineKind::Double => "double",
        BarlineKind::Final => "final",
        BarlineKind::RepeatStart => "repeat start",
        BarlineKind::RepeatEnd => "repeat end",
        BarlineKind::RepeatBoth => "repeat end and start",
    };
    let staves: Vec<Value> = page
        .staves
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let system = page.systems.iter().position(|y| y.staves.contains(&i)).unwrap_or(0);
            let clef = &page.clefs[i];
            let joined = |r: &std::ops::Range<usize>| r.contains(&i) && r.contains(&(i + 1));
            let joint = match page.systems.get(system) {
                Some(y) if y.parts.iter().any(joined) => "part",
                Some(y) if joined(&y.staves) => "system",
                _ => "separate",
            };
            json!({"sure": percent(sure.staves[i]), "lines": staff_lines(s), "s": round(s.spacing_at((s.x0 + s.x1) / 2.0)), "system": system,
                "joint": joint, "clef": clef_name(clef),
                "changes": page.clef_changes.iter().filter(|c| c.staff == i).map(|c| json!({"x": round(c.x), "clef": clef_name(c)})).collect::<Vec<_>>(), "key": page.keys[system], "single": s.single})
        })
        .collect();
    let barlines: Vec<Value> = page
        .barlines
        .iter()
        .zip(&sure.barlines)
        .map(|(b, &c)| {
            json!({"sure": percent(c), "staff": b.staff, "x": round(b.x), "y": round(b.y), "s": round(spacing(b.staff, b.x)), "kind": bar(b.kind)})
        })
        .collect();
    let dynamics: Vec<Value> = page
        .dynamics
        .iter()
        .zip(&sure.dynamics)
        .map(|(d, &c)| {
            json!({"sure": percent(c), "staff": d.staff, "x": round(d.x), "y": round(d.y), "w": round(d.half_width), "h": round(d.half_height), "mark": d.mark})
        })
        .collect();
    let accidentals: Vec<Value> = page
        .accidentals
        .iter()
        .zip(&sure.accidentals)
        .map(|(a, &c)| {
            json!({"sure": percent(c), "manual": a.manual, "staff": a.staff, "x": round(a.x), "y": round(a.y), "w": round(a.half_width), "above": round(a.above),
                "below": round(a.below), "kind": accidental(a.kind), "step": a.step})
        })
        .collect();
    let rests: Vec<Value> = page
        .rests
        .iter()
        .zip(&sure.rests)
        .map(|(r, &c)| {
            json!({"sure": percent(c), "manual": r.manual, "staff": r.staff, "measure": r.measure, "x": round(r.x), "y": round(r.y), "w": round(r.half_width),
                "h": round(r.half_height), "step": r.step, "value": r.value, "dots": r.dots, "dot": r.dot.map(|(x, y)| [round(x), round(y)]), "triplet": r.triplet})
        })
        .collect();
    let notes: Vec<Value> = page
        .heads
        .iter()
        .zip(sounds(page))
        .zip(&sure.notes)
        .map(|((h, sound), &c)| {
            let stem = h.stem.map(|s| if s == StemDirection::Up { "up" } else { "down" });
            json!({"sure": percent(c), "manual": h.manual, "staff": h.staff, "measure": h.measure, "x": round(h.x), "y": round(h.y),
                "s": round(h.size * spacing(h.staff, h.x)), "step": h.step, "filled": h.kind[0].value == HeadKind::Filled,
                "value": h.value, "dots": h.dots, "dot": h.dot.map(|(x, y)| [round(x), round(y)]), "beam": h.beam, "cue": h.size < 0.9, "cross": h.cross, "grace": h.grace.map(|g| if g == Grace::Slash { "slash" } else { "plain" }), "triplet": h.triplet, "stem": stem,
                "accidental": h.accidental.map(accidental), "pitch": sound.pitch, "alter": sound.alter,
                "end": h.stem_end.map(|(x, y)| [round(x), round(y)]), "chord": sound.chord})
        })
        .collect();
    let curves: Vec<Value> = page
        .curves
        .iter()
        .zip(&sure.curves)
        .map(|(c, &sure)| {
            let (x, y) = c.middle();
            let point = |p: &(f32, f32)| [round(p.0), round(p.1)];
            let parts: Vec<Vec<[f64; 2]>> = c.parts.iter().map(|p| p.iter().map(point).collect()).collect();
            json!({"sure": percent(sure), "manual": c.manual, "staff": c.staff, "x": round(x), "y": round(y), "s": round(spacing(c.staff, x)),
                "tie": c.kind == CurveKind::Tie, "dashed": c.dashed, "above": c.above, "from": c.from, "to": c.to, "parts": parts})
        })
        .collect();
    let articulations: Vec<Value> = page
        .articulations
        .iter()
        .zip(&sure.articulations)
        .map(|(a, &c)| {
            let kind = match a.kind {
                ArticulationKind::Staccato => "staccato",
                ArticulationKind::Tenuto => "tenuto",
                ArticulationKind::Accent => "accent",
                ArticulationKind::Marcato => "marcato",
                ArticulationKind::Fermata => "fermata",
                ArticulationKind::Arpeggio => "arpeggio",
                ArticulationKind::Trill => "trill",
                ArticulationKind::Tremolo => "tremolo",
                ArticulationKind::Bracket => "bracket",
            };
            json!({"sure": percent(c), "manual": a.manual, "staff": a.staff, "kind": kind, "x": round(a.x), "y": round(a.y),
                "w": round(a.half_width), "h": round(a.half_height), "above": a.above, "note": a.head, "to": a.to, "strokes": a.strokes, "rest": a.rest})
        })
        .collect();
    let hairpins: Vec<Value> = page
        .hairpins
        .iter()
        .zip(&sure.hairpins)
        .enumerate()
        .map(|(i, (h, &c))| {
            let (x, y) = h.middle();
            json!({"sure": percent(c), "manual": h.manual, "staff": h.staff, "x": round(x), "y": round(y), "s": round(spacing(h.staff, x)), "from": [round(h.from.0), round(h.from.1)],
                "to": [round(h.to.0), round(h.to.1)], "opening": round(h.opening), "opens": h.kind == HairpinKind::Crescendo,
                "next": second_half(page, i)})
        })
        .collect();
    let octaves: Vec<Value> = page
        .octaves
        .iter()
        .zip(&sure.octaves)
        .map(|(o, &c)| {
            let (x, y) = o.middle();
            json!({"sure": percent(c), "manual": o.manual, "staff": o.staff, "x": round(x), "y": round(y), "s": round(spacing(o.staff, x)), "from": [round(o.from.0), round(o.from.1)],
                "to": [round(o.to.0), round(o.to.1)], "above": o.above})
        })
        .collect();
    let endings: Vec<Value> = page
        .endings
        .iter()
        .zip(&sure.endings)
        .map(|(e, &c)| {
            let (x, y) = e.middle();
            json!({"sure": percent(c), "manual": e.manual, "staff": e.staff, "x": round(x), "y": round(y), "s": round(spacing(e.staff, x)), "from": [round(e.from.0), round(e.from.1)],
                "to": [round(e.to.0), round(e.to.1)], "numbers": e.numbers, "begins": e.begins, "closed": e.closed, "measure": e.first, "last": e.last})
        })
        .collect();
    let jumps: Vec<Value> = page
        .jumps
        .iter()
        .zip(&sure.jumps)
        .map(|(j, &c)| {
            json!({"sure": percent(c), "manual": j.manual, "staff": j.staff, "measure": j.measure, "x": round(j.x), "y": round(j.y), "w": round(j.half_width), "h": round(j.half_height), "kind": j.kind.text()})
        })
        .collect();
    let directions: Vec<Value> = page
        .directions
        .iter()
        .zip(&sure.directions)
        .map(|(d, &c)| {
            json!({"sure": percent(c), "manual": d.manual, "staff": d.staff, "measure": d.measure(&page.staves, &page.barlines), "x": round(d.x), "y": round(d.y), "w": round(d.half_width), "h": round(d.half_height), "text": d.text, "framed": d.framed})
        })
        .collect();
    let texts: Vec<Value> = page
        .texts
        .iter()
        .zip(&sure.texts)
        .map(|(t, &c)| {
            json!({"sure": percent(c), "manual": t.manual, "x": round(t.x), "y": round(t.y), "w": round(t.half_width), "h": round(t.half_height), "text": t.text, "kind": t.kind, "verse": t.verse,
                "words": t.places().map(|all| all.iter().map(|p| p.map(round)).collect::<Vec<_>>())})
        })
        .collect();
    let titles = &page.titles;
    let titles = json!({"title": titles.title, "composer": titles.composer, "lyricist": titles.lyricist, "arranger": titles.arranger, "parts": titles.parts});
    let fingerings: Vec<Value> = page
        .fingerings
        .iter()
        .zip(&sure.fingerings)
        .map(|(f, &c)| {
            json!({"sure": percent(c), "manual": f.manual, "staff": f.staff, "note": f.head, "digit": f.digit, "x": round(f.x), "y": round(f.y),
                "w": round(f.half_width), "h": round(f.half_height), "above": f.above, "change": f.change})
        })
        .collect();
    let key_changes: Vec<Value> = page
        .key_changes
        .iter()
        .zip(&sure.key_changes)
        .map(|(k, &c)| {
            let staff = page.systems[k.system].staves.start;
            json!({"sure": percent(c), "manual": k.manual, "staff": staff, "measure": k.measure, "x": round(k.x), "y": round(k.y), "w": round(k.half_width), "h": round(2.2 * spacing(staff, k.x)), "key": k.key,
                "announced": k.announced})
        })
        .collect();
    let measures: Vec<Value> = page
        .rhythm
        .measures
        .iter()
        .filter(|m| m.fit == Fit::Wrong)
        .map(|m| {
            let s = &page.staves[m.staff];
            let edge = |x: f32| [round(x), round(s.y_at(-2.6, x)), round(s.y_at(2.6, x))];
            json!({"staff": m.staff, "measure": m.measure, "from": edge(m.x0), "to": edge(m.x1), "sum": m.sum})
        })
        .collect();
    let changes: Vec<Value> = page
        .clef_changes
        .iter()
        .zip(&sure.clef_changes)
        .map(|(c, &sure)| {
            json!({"sure": percent(sure), "staff": c.staff, "x": round(c.x), "y": round(page.staves[c.staff].center_y(c.x)),
                "w": round(c.half_width), "h": round(2.0 * spacing(c.staff, c.x)), "clef": clef_name(c)})
        })
        .collect();
    let clefs = page
        .clefs
        .iter()
        .zip(&sure.clefs)
        .filter(|c| c.0.score > 0.0)
        .map(|(c, &clef)| {
            let kind = match (c.kind, c.step) {
                (ClefKind::G, _) if c.octave < 0 => "Treble clef, an octave lower",
                (ClefKind::G, _) => "Treble clef",
                (ClefKind::F, _) => "Bass clef",
                (ClefKind::C, 2) => "Tenor clef",
                (ClefKind::C, _) => "Alto clef",
                (ClefKind::Percussion, _) => "Percussion clef",
            };
            let y = page.staves[c.staff].center_y(c.x);
            json!({"sure": percent(clef), "staff": c.staff, "x": round(c.x), "y": round(y), "w": round(c.half_width),
            "h": round(2.2 * spacing(c.staff, c.x)), "text": kind})
        });
    let main = page.meter.iter().map(|m| (m, sure.meter));
    let later = page.meter_changes.iter().map(|c| &c.meter);
    let all_meters = main.chain(later.zip(sure.meter_changes.iter().copied()));
    let meters = all_meters.flat_map(|(m, c)| {
        let text = match m.symbol {
            Some(MeterSymbol::Common) => "Common time".into(),
            Some(MeterSymbol::Cut) => "Cut time".into(),
            None => format!("Time signature {}/{}", m.beats, m.beat_type),
        };
        m.places.iter().map(move |&(staff, [x, y, w, h])| {
            json!({"sure": percent(c), "staff": staff, "x": round(x), "y": round(y), "w": round(w), "h": round(h), "text": text})
        })
    });
    let signatures: Vec<Value> = clefs.chain(meters).collect();
    let meter = page.meter.as_ref().map(|m| match m.symbol {
        Some(MeterSymbol::Common) => "C".into(),
        Some(MeterSymbol::Cut) => "C|".into(),
        None => format!("{}/{}", m.beats, m.beat_type),
    });
    let lyrics = page.lyrics.iter().map(|s| {
        let syllabic = format!("{:?}", s.syllabic).to_lowercase();
        json!({"sure": percent(s.score), "manual": s.manual, "added": s.added, "written": s.is_certain(), "staff": s.staff, "verse": s.verse,
            "x": round(s.x), "y": round(s.y), "w": round(s.half_width), "h": round(s.half_height), "text": s.text, "hyphen": s.hyphen,
            "number": s.number.as_ref().map(|n| json!({"text": n.text, "x": round(n.x), "y": round(n.y), "w": round(n.half_width)})),
            "hyphens": s.hyphens.iter().map(|p| p.map(round)).collect::<Vec<_>>(),
            "held": s.held, "line": s.extender.map(|line| line.map(round)),
            "syllabic": syllabic, "note": s.head})
    });
    let lyrics: Vec<Value> = lyrics.collect();
    let german = is_german(&page.chords);
    let places = chord_places(page);
    let chords = page.chords.iter().zip(places).zip(&sure.chords);
    let chords = chords.map(|((c, place), &sure)| {
        let note = |(letter, alter): (char, i32)| json!({"step": letter.to_string(), "alter": alter});
        let meaning = harmony(&c.text, german);
        json!({"sure": percent(sure), "manual": c.on.is_some(), "added": c.added, "known": meaning.is_some(), "staff": c.staff,
            "x": round(c.x), "y": round(c.y), "w": round(c.half_width), "h": round(c.half_height), "on": round(place.x),
            "text": c.text, "measure": place.measure, "onset": place.onset, "root": meaning.as_ref().map(|m| note(m.root)),
            "kind": meaning.as_ref().map(|m| m.kind), "bass": meaning.as_ref().and_then(|m| m.bass).map(note)})
    });
    let chords: Vec<Value> = chords.collect();
    let parts = instruments(page);
    let open_curves = page.open_curves.iter().map(|c| {
        let points: Vec<[f64; 2]> = c.points.iter().map(|p| [round(p.0), round(p.1)]).collect();
        json!({"staff": c.staff, "above": c.above, "leaves": c.leaves, "points": points})
    });
    let open_curves: Vec<Value> = open_curves.collect();
    let pedal_lines = page.pedal_lines.iter().map(|l| {
        let changes: Vec<f64> = l.changes.iter().map(|&x| round(x)).collect();
        let (x, y) = l.middle();
        // Tips and both hooks tell it from other lines.
        let clear = l.manual || !l.changes.is_empty() || l.opens && l.closes;
        json!({"staff": l.staff, "from": [round(l.from.0), round(l.from.1)], "to": [round(l.to.0), round(l.to.1)], "changes": changes,
            "opens": l.opens, "closes": l.closes, "x": round(x), "y": round(y), "s": round(spacing(l.staff, x)), "manual": l.manual,
            "sure": if clear { 95 } else { 70 }})
    });
    let pedal_lines: Vec<Value> = pedal_lines.collect();
    let trill_lines = page.trill_lines.iter().map(|l| {
        let (x, y) = l.middle();
        json!({"staff": l.staff, "note": l.head, "from": [round(l.from.0), round(l.from.1)], "to": [round(l.to.0), round(l.to.1)],
            "opens": l.opens, "closes": l.closes, "x": round(x), "y": round(y), "s": round(spacing(l.staff, x)), "manual": l.manual,
            "sure": if l.manual || l.opens { 95 } else { 80 }})
    });
    let trill_lines: Vec<Value> = trill_lines.collect();
    json!({"musicxml": to_musicxml(page), "hairpins": hairpins, "articulations": articulations, "octaves": octaves, "endings": endings, "jumps": jumps, "directions": directions, "texts": texts, "titles": titles, "fingerings": fingerings, "keychanges": key_changes, "signatures": signatures, "changes": changes, "keys": page.keys, "parts": parts, "lyrics": lyrics, "chords": chords, "meter": meter, "measures": measures, "length": page.rhythm.length, "staves": staves, "barlines": barlines, "dynamics": dynamics, "accidentals": accidentals, "rests": rests,
        "notes": notes, "curves": curves, "opencurves": open_curves, "pedallines": pedal_lines, "trilllines": trill_lines})
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use omr_core::Hairpin;

    #[test]
    fn empty_page_gives_empty_lists() {
        let page = Recognizer::new(&GrayImage::from_pixel(300, 300, image::Luma([255]))).run(&Corrections::default());
        let json: Value = serde_json::from_str(&to_json(&page)).unwrap();
        assert_eq!(json["notes"], json!([]));
        assert_eq!(json["staves"], json!([]));
    }

    #[test]
    fn halves_of_a_hairpin_are_linked() {
        let path = format!("{}/../../testdata/fixtures/graces.png", env!("CARGO_MANIFEST_DIR"));
        let mut page = omr_core::recognize(&image::open(path).unwrap().into_luma8());
        let staves = [0, 1].map(|i| page.systems[i].staves.start);
        let end = page.barlines.iter().filter(|b| b.staff == staves[0]).map(|b| b.x);
        let end = end.fold(f32::MIN, f32::max);
        let start = page.heads.iter().filter(|h| h.staff == staves[1]).map(|h| h.x);
        let start = start.fold(f32::MAX, f32::min);
        let hairpin = |staff: usize, from: f32, to: f32| {
            let y = page.staves[staff].center_y(from) - 60.0;
            Hairpin {
                staff,
                kind: HairpinKind::Crescendo,
                from: (from, y),
                to: (to, y),
                opening: 10.0,
                score: 1.0,
                manual: true,
            }
        };
        page.hairpins = vec![
            hairpin(staves[0], end - 100.0, end),
            hairpin(staves[1], start - 10.0, start + 90.0),
            hairpin(staves[1], start + 100.0, start + 150.0),
        ];
        page.dynamics.clear();
        let json: Value = serde_json::from_str(&to_json(&page)).unwrap();
        let next: Vec<&Value> = json["hairpins"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| &h["next"])
            .collect();
        assert_eq!(next, [&json!(1), &Value::Null, &Value::Null]);
    }

    /// The pages of a document may be read by different workers.
    #[test]
    fn saved_pages_give_the_same_document() {
        let read = |name: &str| {
            let path = format!("{}/../../testdata/fixtures/{name}.png", env!("CARGO_MANIFEST_DIR"));
            omr_core::recognize(&image::open(path).unwrap().into_luma8())
        };
        let write = || {
            INPUT.set(b"[0, 1]".to_vec());
            let length = document_run();
            RESULT.with_borrow(|r| String::from_utf8(r[..length].to_vec()).unwrap())
        };
        ["duet-1", "duet-2"]
            .iter()
            .enumerate()
            .for_each(|(i, name)| set_page(i, Some(read(name))));
        let original = write();
        assert!(original.contains("<note"));
        let saved = [0, 1].map(|i| {
            assert_ne!(page_save(i), 0);
            RESULT.take()
        });
        document_clear();
        INPUT.set(b"[0, 1]".to_vec());
        assert_eq!(document_run(), 0);
        for (i, page) in saved.into_iter().enumerate() {
            INPUT.set(page);
            assert!(page_load(i));
        }
        assert_eq!(write(), original);
        INPUT.set(vec![1, 2, 3]);
        assert!(!page_load(0));
    }

    #[test]
    fn pages_are_cut_as_found_or_as_the_user_wants() {
        let table = GrayImage::from_fn(400, 300, |x, y| {
            image::Luma([if (100..300).contains(&x) && (50..250).contains(&y) {
                220
            } else {
                60
            }])
        });
        let cuts = |corners: &str| -> Vec<Cut> {
            INPUT.set(table.as_raw().clone());
            sheets_find(400, 300, corners == "null");
            INPUT.set(corners.into());
            // The original is twice as large.
            let length = sheets_cuts(800, 600);
            RESULT.with_borrow(|r| serde_json::from_slice(&r[..length]).unwrap())
        };
        // There are no staves, so nothing is found.
        for corners in ["null", "[]"] {
            assert_eq!((cuts(corners).len(), cuts(corners)[0].size), (1, (800, 600)));
        }
        let by_hand = cuts("[[[200, 100], [600, 100], [600, 500], [200, 500]], [[0, 0], [90, 0], [90, 50], [0, 50]]]");
        assert_eq!(
            by_hand.iter().map(|c| c.size).collect::<Vec<_>>(),
            [(400, 400), (90, 50)]
        );
        let (first, [x, y, w, h]) = (&by_hand[0], by_hand[0].region);
        assert_eq!(first.drawn, (w, h));
        let shade = |x: u32, y: u32| table.get_pixel((x / 2).min(399), (y / 2).min(299))[0];
        let part = (0..w * h).flat_map(|i| [shade(x + i % w, y + i / w), 1, 2, 255]);
        INPUT.set(serde_json::to_vec(first).unwrap());
        sheet_open();
        INPUT.set(part.collect());
        assert_eq!(sheet_cut(), 4 * 400 * 400);
        // Only paper; the pixels at the edge may be mixed with the table.
        let inside = |i: usize| (2..398).contains(&(i % 400)) && (2..398).contains(&(i / 400));
        assert!(
            RESULT
                .take()
                .chunks(4)
                .enumerate()
                .all(|(i, p)| !inside(i) || p == [220, 1, 2, 255])
        );
        assert_eq!(sheet_cut(), 0, "each cut is used once");
    }
}

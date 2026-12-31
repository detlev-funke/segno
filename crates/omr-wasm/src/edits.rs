//! Corrections as they come from the editor: one list in the order in which they were made.

use omr_core::corrections::{
    AccidentalAt, ArticulationAt, Change, ChordAt, ClefAt, Corrections, CurveAt, DirectionAt, DynamicAt, EndingAt,
    FingeringAt, HairpinAt, Joint, JumpAt, NoteAt, OctaveAt, PedalAt, Point, RestAt, StaffFrame, SyllableAt, TextAt,
    Titles, TrillLineAt,
};
use omr_core::{
    AccidentalKind, ArticulationKind, BREATH, BarlineKind, ClefKind, ClefSign, CurveKind, Grace, HairpinKind, JumpKind,
    MeterSymbol, PEDAL, RELEASE, StemDirection, TextKind,
};
use serde::Deserialize;

/// `at` is the center of the symbol that is replaced or removed, `on` a point on the middle line of a staff.
#[derive(Deserialize)]
#[serde(tag = "layer", rename_all = "lowercase")]
pub enum Edit {
    Staves {
        at: Option<Point>,
        new: Option<Frame>,
    },
    Joints {
        on: Point,
        joint: JointName,
    },
    Barlines {
        at: Option<Point>,
        new: Option<Bar>,
    },
    Clefs {
        on: Point,
        clef: String,
    },
    /// Another clef within a line.
    Changes {
        at: Option<Point>,
        new: Option<NewClef>,
    },
    Keys {
        on: Point,
        key: i32,
    },
    /// "3/4", "C", "C|", or empty if there is none.
    Meter {
        meter: String,
    },
    Accidentals {
        at: Option<Point>,
        new: Option<Sign>,
    },
    Rests {
        at: Option<Point>,
        new: Option<Rest>,
    },
    Dynamics {
        at: Option<Point>,
        new: Option<Mark>,
    },
    Articulations {
        at: Option<Point>,
        new: Option<Articulation>,
    },
    Octaves {
        at: Option<Point>,
        new: Option<Octave>,
    },
    Pedallines {
        at: Option<Point>,
        new: Option<PedalBracket>,
    },
    Trilllines {
        at: Option<Point>,
        new: Option<WavyLine>,
    },
    Hairpins {
        at: Option<Point>,
        new: Option<Hairpin>,
    },
    Endings {
        at: Option<Point>,
        new: Option<Ending>,
    },
    Jumps {
        at: Option<Point>,
        new: Option<Jump>,
    },
    /// Another key from a measure on.
    KeyChanges {
        at: Option<Point>,
        new: Option<NewKey>,
    },
    Notes {
        at: Option<Point>,
        new: Option<Note>,
    },
    Curves {
        at: Option<Point>,
        new: Option<Curve>,
    },
    Lyrics {
        at: Option<Point>,
        new: Option<Syllable>,
    },
    Chords {
        at: Option<Point>,
        new: Option<Chord>,
    },
    /// Words beside a staff, such as those for the tempo.
    Directions {
        at: Option<Point>,
        new: Option<Direction>,
    },
    /// The digits 1 to 5 at the notes, for the fingers.
    Fingerings {
        at: Option<Point>,
        new: Option<Fingering>,
    },
    /// Lines of text that is not sung
    Texts {
        at: Option<Point>,
        new: Option<TextLine>,
    },
    /// The names are missing in corrections that were stored before they were read from the page.
    Titles {
        title: String,
        composer: String,
        #[serde(default)]
        lyricist: String,
        #[serde(default)]
        arranger: String,
        parts: Vec<String>,
    },
}

#[derive(Deserialize)]
pub struct TextLine {
    on: Point,
    text: String,
    kind: TextKind,
    verse: Option<u32>,
}

/// Each end as (x, y of the top line, y of the bottom line).
#[derive(Deserialize)]
pub struct Frame {
    left: (f32, f32, f32),
    right: (f32, f32, f32),
    single: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JointName {
    Separate,
    System,
    Part,
}

#[derive(Deserialize)]
pub struct NewClef {
    on: Point,
    clef: String,
}

#[derive(Deserialize)]
pub struct Bar {
    on: Point,
    kind: String,
}

#[derive(Deserialize)]
pub struct Sign {
    on: Point,
    step: i32,
    kind: SignName,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignName {
    Flat,
    Natural,
    Sharp,
    DoubleSharp,
    DoubleFlat,
}

#[derive(Deserialize)]
pub struct Rest {
    on: Point,
    step: i32,
    value: u32,
    dots: u32,
    #[serde(default)]
    triplet: bool,
}

#[derive(Deserialize)]
pub struct Mark {
    on: Point,
    y: f32,
    mark: String,
}

#[derive(Deserialize)]
pub struct Articulation {
    on: Point,
    y: f32,
    kind: ArticulationName,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArticulationName {
    Staccato,
    Tenuto,
    Accent,
    Marcato,
    Fermata,
    Arpeggio,
    Trill,
    Tremolo,
    Bracket,
}

/// Crescendo if it opens to the right.
#[derive(Deserialize)]
pub struct Hairpin {
    on: Point,
    opens: bool,
    from: Point,
    to: Point,
}

/// Bracket for the pedal. `opens` and `closes` are false if it goes on from the line before or in the next one.
#[derive(Deserialize)]
pub struct PedalBracket {
    on: Point,
    from: Point,
    to: Point,
    changes: Vec<f32>,
    opens: bool,
    closes: bool,
}

/// Wavy line behind a trill. `opens` and `closes`: see [`PedalBracket`]
#[derive(Deserialize)]
pub struct WavyLine {
    on: Point,
    from: Point,
    to: Point,
    opens: bool,
    closes: bool,
}

/// An octave up if it is above the staff, or down below it.
#[derive(Deserialize)]
pub struct Octave {
    on: Point,
    above: bool,
    from: Point,
    to: Point,
}

/// Bracket with the numbers of the repetitions. `begins` and `closed` are false if it goes on from the line before or in
/// the next one.
#[derive(Deserialize)]
pub struct Ending {
    on: Point,
    numbers: Vec<u32>,
    from: Point,
    to: Point,
    begins: bool,
    closed: bool,
}

/// `kind` is one of the texts of [`JumpKind`].
#[derive(Deserialize)]
pub struct Jump {
    on: Point,
    y: f32,
    kind: String,
}

#[derive(Deserialize)]
pub struct Direction {
    on: Point,
    y: f32,
    text: String,
    /// Missing in corrections that were stored before rehearsal marks were read.
    #[serde(default)]
    framed: bool,
}

/// `on` is the center of the head it belongs to, `place` that of the digit.
#[derive(Deserialize)]
pub struct Fingering {
    on: Point,
    place: Point,
    digit: u8,
}

#[derive(Deserialize)]
pub struct NewKey {
    on: Point,
    key: i32,
}

#[derive(Deserialize)]
pub struct Note {
    on: Point,
    step: i32,
    value: u32,
    dots: u32,
    stem: Option<StemName>,
    beam: bool,
    cue: bool,
    /// Missing in corrections that were stored before triplets were read.
    #[serde(default)]
    triplet: bool,
    #[serde(default)]
    grace: Option<GraceName>,
}

/// Tie or slur between two heads, given by their centers.
#[derive(Deserialize)]
pub struct Curve {
    tie: bool,
    #[serde(default)]
    dashed: bool,
    above: Option<bool>,
    from: Point,
    to: Point,
}

/// `on` is the place of its note, `verse` counts from 0, and `hyphen` tells that the word goes on. `held`: does a line behind it
/// show how long it is held? Without a value, there is one if it is printed.
#[derive(Deserialize)]
pub struct Syllable {
    on: Point,
    verse: usize,
    text: String,
    #[serde(default)]
    number: Option<String>,
    hyphen: bool,
    #[serde(default)]
    held: Option<bool>,
}

/// `on` is where it belongs, `place` its center in the image, or null if it is not there.
#[derive(Deserialize)]
pub struct Chord {
    on: Point,
    place: Option<Point>,
    text: String,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GraceName {
    Plain,
    Slash,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StemName {
    Up,
    Down,
}

/// Marks that MusicXML knows as elements.
const MARKS: [&str; 15] = [
    "pppp", "ppp", "pp", "p", "mp", "mf", "f", "ff", "fff", "ffff", "sf", "sfz", "sffz", "fp", "fz",
];

fn change<A, B>(at: Option<Point>, new: Option<A>, convert: impl Fn(A) -> B) -> Change<B> {
    Change {
        at,
        new: new.map(convert),
    }
}

pub fn corrections(edits: Vec<Edit>) -> Corrections {
    let mut out = Corrections::default();
    for edit in edits {
        match edit {
            Edit::Staves { at, new } => out.staves.push(change(at, new, |f| StaffFrame {
                left: f.left,
                right: f.right,
                single: f.single,
            })),
            Edit::Joints { on, joint } => {
                let joint = match joint {
                    JointName::Separate => Joint::Separate,
                    JointName::System => Joint::System,
                    JointName::Part => Joint::Part,
                };
                out.joints.push((on, joint));
            }
            Edit::Barlines { at, new } => out.barlines.push(change(at, new, |b| (b.on, bar(&b.kind)))),
            Edit::Clefs { on, clef } => {
                out.clefs.push((on, clef_sign(&clef)));
            }
            Edit::Changes { at, new } => out.clef_changes.push(change(at, new, |c| {
                let clef = clef_sign(&c.clef);
                ClefAt { on: c.on, clef }
            })),
            Edit::Keys { on, key } => out.keys.push((on, key)),
            Edit::Meter { meter } => out.meter = Some(time(&meter)),
            Edit::Accidentals { at, new } => out.accidentals.push(change(at, new, |s| AccidentalAt {
                on: s.on,
                step: s.step,
                kind: match s.kind {
                    SignName::Flat => AccidentalKind::Flat,
                    SignName::Natural => AccidentalKind::Natural,
                    SignName::Sharp => AccidentalKind::Sharp,
                    SignName::DoubleSharp => AccidentalKind::DoubleSharp,
                    SignName::DoubleFlat => AccidentalKind::DoubleFlat,
                },
            })),
            Edit::Rests { at, new } => out.rests.push(change(at, new, |r| RestAt {
                on: r.on,
                step: r.step,
                value: value(r.value),
                dots: r.dots.min(3),
                triplet: r.triplet,
            })),
            Edit::Dynamics { at, new } => {
                let new = new.filter(|m| {
                    [BREATH, PEDAL, RELEASE].contains(&m.mark.as_str()) || MARKS.contains(&m.mark.as_str())
                });
                out.dynamics.push(change(at, new, |m| DynamicAt {
                    on: m.on,
                    y: m.y,
                    mark: m.mark,
                }));
            }
            Edit::Articulations { at, new } => out.articulations.push(change(at, new, |a| ArticulationAt {
                on: a.on,
                y: a.y,
                kind: match a.kind {
                    ArticulationName::Staccato => ArticulationKind::Staccato,
                    ArticulationName::Tenuto => ArticulationKind::Tenuto,
                    ArticulationName::Accent => ArticulationKind::Accent,
                    ArticulationName::Marcato => ArticulationKind::Marcato,
                    ArticulationName::Fermata => ArticulationKind::Fermata,
                    ArticulationName::Arpeggio => ArticulationKind::Arpeggio,
                    ArticulationName::Trill => ArticulationKind::Trill,
                    ArticulationName::Tremolo => ArticulationKind::Tremolo,
                    ArticulationName::Bracket => ArticulationKind::Bracket,
                },
            })),
            Edit::Octaves { at, new } => out.octaves.push(change(at, new, |o| OctaveAt {
                on: o.on,
                above: o.above,
                from: o.from,
                to: o.to,
            })),
            Edit::Pedallines { at, new } => out.pedal_lines.push(change(at, new, |l| PedalAt {
                on: l.on,
                from: l.from,
                to: l.to,
                changes: l.changes,
                opens: l.opens,
                closes: l.closes,
            })),
            Edit::Trilllines { at, new } => out.trill_lines.push(change(at, new, |l| TrillLineAt {
                on: l.on,
                from: l.from,
                to: l.to,
                opens: l.opens,
                closes: l.closes,
            })),
            Edit::Hairpins { at, new } => out.hairpins.push(change(at, new, |h| HairpinAt {
                on: h.on,
                kind: if h.opens {
                    HairpinKind::Crescendo
                } else {
                    HairpinKind::Diminuendo
                },
                from: h.from,
                to: h.to,
            })),
            Edit::Endings { at, new } => out.endings.push(change(at, new, |e| EndingAt {
                on: e.on,
                numbers: e.numbers,
                from: e.from,
                to: e.to,
                begins: e.begins,
                closed: e.closed,
            })),
            Edit::Jumps { at, new } => {
                let known = |j: Jump| JumpKind::from_text(&j.kind).map(|kind| JumpAt { on: j.on, y: j.y, kind });
                out.jumps.push(Change {
                    at,
                    new: new.and_then(known),
                });
            }
            Edit::KeyChanges { at, new } => out.key_changes.push(change(at, new, |k| (k.on, k.key))),
            Edit::Notes { at, new } => out.notes.push(change(at, new, |n| NoteAt {
                on: n.on,
                step: n.step,
                value: value(n.value),
                dots: n.dots.min(3),
                stem: n.stem.map(|s| match s {
                    StemName::Up => StemDirection::Up,
                    StemName::Down => StemDirection::Down,
                }),
                beam: n.beam,
                cue: n.cue,
                triplet: n.triplet,
                grace: n.grace.map(|g| match g {
                    GraceName::Plain => Grace::Plain,
                    GraceName::Slash => Grace::Slash,
                }),
            })),
            Edit::Curves { at, new } => out.curves.push(change(at, new, |c| CurveAt {
                kind: if c.tie { CurveKind::Tie } else { CurveKind::Slur },
                dashed: c.dashed,
                above: c.above,
                from: c.from,
                to: c.to,
            })),
            Edit::Lyrics { at, new } => out.lyrics.push(change(at, new, |s| SyllableAt {
                on: s.on,
                verse: s.verse.min(MAX_VERSE),
                text: s.text,
                number: s.number,
                hyphen: s.hyphen,
                held: s.held,
            })),
            Edit::Chords { at, new } => out.chords.push(change(at, new, |c| ChordAt {
                on: c.on,
                place: c.place,
                text: c.text,
            })),
            Edit::Directions { at, new } => out.directions.push(change(at, new, |d| DirectionAt {
                on: d.on,
                y: d.y,
                text: d.text,
                framed: d.framed,
            })),
            Edit::Fingerings { at, new } => {
                let new = new.filter(|f| (1..=5).contains(&f.digit));
                out.fingerings.push(change(at, new, |f| FingeringAt {
                    on: f.on,
                    place: f.place,
                    digit: f.digit,
                }));
            }
            Edit::Texts { at, new } => out.texts.push(change(at, new, |t| TextAt {
                on: t.on,
                text: t.text,
                kind: t.kind,
                verse: t.verse,
            })),
            Edit::Titles {
                title,
                composer,
                lyricist,
                arranger,
                parts,
            } => {
                out.titles = Titles {
                    title,
                    composer,
                    lyricist,
                    arranger,
                    parts,
                };
            }
        }
    }
    out
}

/// The last verse, counted from 0.
const MAX_VERSE: usize = 9;

/// Note values are powers of two up to a 64th.
fn value(v: u32) -> u32 {
    v.clamp(1, 64).next_power_of_two()
}

/// Letter and number of the line, counted from the bottom, then the octave if the notes sound lower
fn clef_sign(name: &str) -> ClefSign {
    let kind = match name.as_bytes().first() {
        Some(b'F') => ClefKind::F,
        Some(b'C') => ClefKind::C,
        Some(b'P') => ClefKind::Percussion,
        _ => ClefKind::G,
    };
    let number = |part: Option<&str>| part.and_then(|n| n.parse::<i32>().ok());
    let line = number(name.get(1..2)).unwrap_or(2);
    let octave = number(name.get(2..)).unwrap_or(0);
    (kind, 2 * (line.clamp(1, 5) - 3), octave.clamp(-1, 0))
}

fn bar(name: &str) -> BarlineKind {
    match name {
        "double" => BarlineKind::Double,
        "final" => BarlineKind::Final,
        "repeat start" => BarlineKind::RepeatStart,
        "repeat end" => BarlineKind::RepeatEnd,
        "repeat end and start" => BarlineKind::RepeatBoth,
        _ => BarlineKind::Single,
    }
}

fn time(text: &str) -> Option<(u32, u32, Option<MeterSymbol>)> {
    match text {
        "C" => Some((4, 4, Some(MeterSymbol::Common))),
        "C|" => Some((2, 2, Some(MeterSymbol::Cut))),
        _ => {
            let (beats, beat_type) = text.split_once('/')?;
            let beats = beats.trim().parse().ok().filter(|b| (1..=32).contains(b))?;
            Some((beats, value(beat_type.trim().parse().ok()?), None))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omr_core::Until;

    #[test]
    fn edits_from_the_browser() {
        let json = r#"[
            {"layer":"notes","at":[10.5,20],"new":null},
            {"layer":"notes","at":null,"new":{"on":[1,2],"step":-3,"value":8,"dots":1,"stem":"up","beam":true,"cue":false}},
            {"layer":"curves","at":null,"new":{"tie":true,"above":null,"from":[1,2],"to":[3,4]}},
            {"layer":"hairpins","at":[5,6],"new":{"on":[1,2],"opens":false,"from":[1,8],"to":[9,8]}},
            {"layer":"articulations","at":[5,6],"new":{"on":[1,2],"y":3,"kind":"fermata"}},
            {"layer":"pedallines","at":null,"new":{"on":[1,2],"from":[1,9],"to":[9,9],"changes":[4.5],"opens":true,"closes":false}},
            {"layer":"trilllines","at":[5,6],"new":{"on":[1,2],"from":[1,3],"to":[9,3],"opens":false,"closes":true}},
            {"layer":"octaves","at":null,"new":{"on":[1,2],"above":true,"from":[1,8],"to":[9,8]}},
            {"layer":"endings","at":null,"new":{"on":[1,2],"numbers":[1,2],"from":[1,8],"to":[9,8],"begins":true,"closed":false}},
            {"layer":"jumps","at":[5,6],"new":{"on":[1,2],"y":3,"kind":"D.S. al Coda"}},
            {"layer":"jumps","at":[5,6],"new":{"on":[1,2],"y":3,"kind":"elsewhere"}},
            {"layer":"keychanges","at":null,"new":{"on":[1,2],"key":-3}},
            {"layer":"lyrics","at":[5,6],"new":{"on":[1,2],"verse":1,"text":"Glo","hyphen":true}},
            {"layer":"chords","at":null,"new":{"on":[1,2],"place":null,"text":"Bb7"}},
            {"layer":"directions","at":[5,6],"new":{"on":[1,2],"y":3,"text":"poco rit."}},
            {"layer":"fingerings","at":[5,6],"new":{"on":[1,2],"place":[1,9],"digit":3}},
            {"layer":"fingerings","at":[5,6],"new":{"on":[1,2],"place":[1,9],"digit":6}},
            {"layer":"clefs","on":[1,2],"clef":"C4"}, {"layer":"clefs","on":[3,4],"clef":"G2-1"},
            {"layer":"meter","meter":"6/8"},
            {"layer":"staves","at":null,"new":{"left":[1,2,3],"right":[9,2,3]}},
            {"layer":"titles","title":"A","composer":"","parts":[]}
        ]"#;
        let c = corrections(serde_json::from_str(json).unwrap());
        assert_eq!(c.notes[0].at, Some((10.5, 20.0)));
        assert_eq!(c.notes[1].new.unwrap().stem, Some(StemDirection::Up));
        assert_eq!(
            c.curves[0].new.map(|c| (c.kind, c.to)),
            Some((CurveKind::Tie, (3.0, 4.0)))
        );
        assert_eq!(c.hairpins[0].new.unwrap().kind, HairpinKind::Diminuendo);
        assert_eq!(c.articulations[0].new.map(|a| a.kind), Some(ArticulationKind::Fermata));
        assert!(c.octaves[0].new.unwrap().above);
        let pedal = c.pedal_lines[0].new.as_ref();
        assert_eq!(
            pedal.map(|l| (&l.changes[..], l.opens, l.closes)),
            Some((&[4.5][..], true, false))
        );
        let trill = c.trill_lines[0].new;
        assert_eq!(
            trill.map(|l| (l.to, l.opens, l.closes)),
            Some(((9.0, 3.0), false, true))
        );
        assert_eq!(c.endings[0].new.as_ref().map(|e| e.numbers.len()), Some(2));
        let jumps: Vec<_> = c.jumps.iter().map(|j| j.new.map(|j| j.kind)).collect();
        assert_eq!(jumps, [Some(JumpKind::DalSegno(Until::Coda)), None]);
        assert_eq!(c.key_changes[0].new, Some(((1.0, 2.0), -3)));
        let syllable = c.lyrics[0].new.as_ref().unwrap();
        assert_eq!(
            (syllable.text.as_str(), syllable.verse, syllable.hyphen),
            ("Glo", 1, true)
        );
        assert_eq!(
            c.chords[0].new.as_ref().map(|c| (c.text.as_str(), c.place)),
            Some(("Bb7", None))
        );
        assert_eq!(
            c.directions[0].new.as_ref().map(|d| (d.text.as_str(), d.y)),
            Some(("poco rit.", 3.0))
        );
        let digits: Vec<_> = c.fingerings.iter().map(|f| f.new.map(|f| (f.digit, f.place))).collect();
        assert_eq!(digits, [Some((3, (1.0, 9.0))), None]);
        assert_eq!(c.clefs[0], ((1.0, 2.0), (ClefKind::C, 2, 0)));
        assert_eq!(c.clefs[1], ((3.0, 4.0), (ClefKind::G, -2, -1)));
        assert_eq!((c.meter, c.staves.len()), (Some(Some((6, 8, None))), 1));
        assert_eq!((time("C|"), time("x")), (Some((2, 2, Some(MeterSymbol::Cut))), None));
    }
}

//! Reads the notes of a MusicXML file, to compare the output with the original score.

use roxmltree::{Document, Node, ParsingOptions};
use std::collections::BTreeSet;

/// Note or rest with its place in the score. Times are in 768ths of a whole note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Note {
    /// From 0, in the order of the file.
    pub measure: usize,
    /// From 0, counted through all parts.
    pub staff: usize,
    pub onset: u32,
    pub duration: u32,
    /// Diatonic number (7 * octave + step from C) and alteration; `None` for rests.
    pub pitch: Option<(i32, i32)>,
}

/// All notes in ascending order.
pub fn notes(musicxml: &str) -> Vec<Note> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(musicxml, options).expect("valid MusicXML");
    let mut out = Vec::new();
    let mut first_staff = 0;
    for part in doc.descendants().filter(|n| n.has_tag_name("part")) {
        let mut divisions = 1;
        let mut staves = 1;
        for (measure, node) in part.children().filter(|n| n.has_tag_name("measure")).enumerate() {
            let (mut time, mut onset) = (0, 0);
            for item in node.children() {
                divisions = number(item, "divisions").unwrap_or(divisions);
                staves = number(item, "staves").unwrap_or(staves);
                let duration = number(item, "duration").unwrap_or(0) * 192 / divisions;
                match item.tag_name().name() {
                    "backup" => time -= duration,
                    "forward" => time += duration,
                    "note" => {
                        if child(item, "chord").is_none() {
                            onset = time;
                            time += duration;
                        }
                        out.push(Note {
                            measure,
                            staff: first_staff + number(item, "staff").unwrap_or(1) as usize - 1,
                            onset: onset as u32,
                            duration: duration as u32,
                            pitch: child(item, "pitch").map(pitch),
                        });
                    }
                    _ => {}
                }
            }
        }
        first_staff += staves as usize;
    }
    out.sort();
    out
}

fn child<'a>(node: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    node.children().find(|n| n.has_tag_name(name))
}

fn number(node: Node, name: &str) -> Option<i32> {
    node.children()
        .find(|n| n.has_tag_name(name))?
        .text()?
        .trim()
        .parse()
        .ok()
}

fn pitch(node: Node) -> (i32, i32) {
    let step = node
        .children()
        .find(|n| n.has_tag_name("step"))
        .and_then(|n| n.text())
        .expect("step");
    let letter = "CDEFGAB".find(step).expect("letter") as i32;
    (
        7 * number(node, "octave").expect("octave") + letter,
        number(node, "alter").unwrap_or(0),
    )
}

/// Tie or slur between two notes given by measure, staff and twice the onset, plus one for all but grace notes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Curve {
    pub tie: bool,
    pub from: (usize, usize, u32),
    pub to: (usize, usize, u32),
    /// Only for ties.
    pub pitch: Option<(i32, i32)>,
}

/// All ties and slurs in ascending order. Those that do not end are left out.
pub fn curves(musicxml: &str) -> Vec<Curve> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(musicxml, options).expect("valid MusicXML");
    let mut out = Vec::new();
    let mut first_staff = 0;
    for part in doc.descendants().filter(|n| n.has_tag_name("part")) {
        // Notes with the curves that begin (true) or end there; for ties, the pitch tells them apart.
        type Key = (bool, (i32, i32));
        let mut ends: Vec<((usize, usize, u32), bool, Key)> = Vec::new();
        let (mut divisions, mut staves) = (1, 1);
        for (measure, node) in part.children().filter(|n| n.has_tag_name("measure")).enumerate() {
            let (mut time, mut onset) = (0, 0);
            for item in node.children() {
                divisions = number(item, "divisions").unwrap_or(divisions);
                staves = number(item, "staves").unwrap_or(staves);
                let duration = number(item, "duration").unwrap_or(0) * 192 / divisions;
                match item.tag_name().name() {
                    "backup" => time -= duration,
                    "forward" => time += duration,
                    "note" => {
                        if child(item, "chord").is_none() {
                            // Grace notes come right before the note at the same time.
                            onset = 2 * time + child(item, "grace").is_none() as i32;
                            time += duration;
                        }
                        let staff = first_staff + number(item, "staff").unwrap_or(1) as usize - 1;
                        let marks = item
                            .descendants()
                            .filter(|n| n.has_tag_name("tied") || n.has_tag_name("slur"));
                        for m in marks {
                            let key = if m.has_tag_name("tied") {
                                (true, child(item, "pitch").map(pitch).expect("only notes are tied"))
                            } else {
                                (
                                    false,
                                    (m.attribute("number").unwrap_or("1").parse().expect("number"), 0),
                                )
                            };
                            let starts = m.attribute("type") == Some("start");
                            ends.push(((measure, staff, onset as u32), starts, key));
                        }
                    }
                    _ => {}
                }
            }
        }
        first_staff += staves as usize;
        // Voices are written one after the other; an end comes before a beginning at the same note.
        ends.sort_by_key(|&((measure, staff, onset), starts, key)| (measure, onset, starts, staff, key));
        let mut open: Vec<((usize, usize, u32), Key)> = Vec::new();
        for (at, starts, key) in ends {
            if starts {
                open.push((at, key));
                continue;
            }
            // Both staves of a part can use the same number at the same time.
            let find = |staff: Option<usize>| {
                let fits = |o: &((usize, usize, u32), Key)| o.1 == key && o.0 != at && staff.is_none_or(|s| o.0.1 == s);
                open.iter().rposition(fits)
            };
            if let Some(i) = find(Some(at.1)).or_else(|| find(None)) {
                let from = open.remove(i).0;
                let pitch = key.0.then_some(key.1);
                out.push(Curve {
                    tie: key.0,
                    from,
                    to: at,
                    pitch,
                });
            }
        }
    }
    out.sort();
    out
}

/// Items that are only in the first or only in the second list; both have to be sorted.
pub fn difference<T: Clone + Ord>(a: &[T], b: &[T]) -> (Vec<T>, Vec<T>) {
    let mut rest = b.to_vec();
    let only_a = a.iter().filter(|n| match rest.binary_search(n) {
        Ok(i) => {
            rest.remove(i);
            false
        }
        Err(_) => true,
    });
    let only_a = only_a.cloned().collect();
    (only_a, rest)
}

/// Syllable with its place in the score.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Lyric {
    pub verse: String,
    pub staff: usize,
    pub measure: usize,
    pub onset: u32,
    pub text: String,
    pub syllabic: String,
}

/// The lyrics, sorted by verse, staff and time.
pub fn lyrics(musicxml: &str) -> Vec<Lyric> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(musicxml, options).expect("valid MusicXML");
    let mut out = Vec::new();
    let mut first_staff = 0;
    for part in doc.descendants().filter(|n| n.has_tag_name("part")) {
        let (mut divisions, mut staves) = (1, 1);
        for (measure, node) in part.children().filter(|n| n.has_tag_name("measure")).enumerate() {
            let (mut time, mut onset) = (0, 0);
            for item in node.children() {
                divisions = number(item, "divisions").unwrap_or(divisions);
                staves = number(item, "staves").unwrap_or(staves);
                let duration = number(item, "duration").unwrap_or(0) * 192 / divisions;
                match item.tag_name().name() {
                    "backup" => time -= duration,
                    "forward" => time += duration,
                    "note" => {
                        if child(item, "chord").is_none() {
                            onset = time;
                            time += duration;
                        }
                        let text = |n: Node, name: &str| {
                            let child = n.children().find(|c| c.has_tag_name(name));
                            child.and_then(|c| c.text()).unwrap_or("").to_string()
                        };
                        out.extend(item.children().filter(|n| n.has_tag_name("lyric")).map(|l| Lyric {
                            verse: l.attribute("number").unwrap_or("1").to_string(),
                            staff: first_staff + number(item, "staff").unwrap_or(1) as usize - 1,
                            measure,
                            onset: onset as u32,
                            text: text(l, "text"),
                            syllabic: text(l, "syllabic"),
                        }));
                    }
                    _ => {}
                }
            }
        }
        first_staff += staves as usize;
    }
    out.sort();
    out
}

/// Chord symbol with its place in the score.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ChordSymbol {
    pub measure: usize,
    pub onset: u32,
    /// Letter and semitones of root and bass
    pub root: (String, i32),
    pub kind: String,
    /// As printed after the root
    pub ending: String,
    pub bass: Option<(String, i32)>,
}

/// The chord symbols of all parts, sorted by time.
pub fn chord_symbols(musicxml: &str) -> Vec<ChordSymbol> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(musicxml, options).expect("valid MusicXML");
    let mut out = Vec::new();
    for part in doc.descendants().filter(|n| n.has_tag_name("part")) {
        let mut divisions = 1;
        for (measure, node) in part.children().filter(|n| n.has_tag_name("measure")).enumerate() {
            let mut time = 0;
            for item in node.children() {
                divisions = number(item, "divisions").unwrap_or(divisions);
                let scaled = |name: &str| number(item, name).unwrap_or(0) * 192 / divisions;
                match item.tag_name().name() {
                    "backup" => time -= scaled("duration"),
                    "note" if child(item, "chord").is_some() => {}
                    "forward" | "note" => time += scaled("duration"),
                    "harmony" => {
                        let note = |name: &str| {
                            let own = item.children().find(|n| n.has_tag_name(name))?;
                            let step = own
                                .children()
                                .find(|n| n.has_tag_name(format!("{name}-step").as_str()))?;
                            let alter = number(own, &format!("{name}-alter")).unwrap_or(0);
                            Some((step.text()?.to_string(), alter))
                        };
                        let kind = item.children().find(|n| n.has_tag_name("kind")).expect("kind");
                        out.push(ChordSymbol {
                            measure,
                            onset: (time + scaled("offset")).max(0) as u32,
                            root: note("root").expect("root"),
                            kind: kind.text().unwrap_or("").to_string(),
                            ending: kind.attribute("text").unwrap_or("").to_string(),
                            bass: note("bass"),
                        });
                    }
                    _ => {}
                }
            }
        }
    }
    out.sort();
    out
}

/// What tells the order of the measures, with the measure it belongs to: repeats, their endings, signs and words. The
/// changes of the key are among them. All parts count as one.
pub fn structure(musicxml: &str) -> BTreeSet<(usize, String)> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(musicxml, options).expect("valid MusicXML");
    let mut out = BTreeSet::new();
    for part in doc.descendants().filter(|n| n.has_tag_name("part")) {
        for (measure, node) in part.children().filter(|n| n.has_tag_name("measure")).enumerate() {
            for item in node.descendants() {
                let own = |name: &str| item.attribute(name).unwrap_or_default();
                let text = match item.tag_name().name() {
                    "repeat" => format!("repeat {}", own("direction")),
                    "ending" => format!("ending {} {}", own("number"), own("type")),
                    "key" => format!("key {}", number(item, "fifths").unwrap_or(0)),
                    "words" => item.text().unwrap_or_default().trim().to_string(),
                    name @ ("segno" | "coda") => name.to_string(),
                    _ => continue,
                };
                out.insert((measure, text));
            }
        }
    }
    out
}

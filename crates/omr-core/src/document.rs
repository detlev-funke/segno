//! Joins pages to one score.
//!
//! Not every instrument is printed in every system: a voice that does not sing for a while is left out. So the staves
//! of all systems are matched with the lines of the score, which are the staves of the largest system. The order of
//! the staves never changes; clefs, the text below a staff and barlines that connect two staves tell which ones are
//! missing.

use crate::curves::OpenCurve;
use crate::heads::NoteHead;
use crate::lyrics::Syllable;
use crate::musicxml::{Before, Crossing, Writer, escape, join};
use crate::prose::{TextKind, TextLine, repeated};
use crate::recognize::Page;
use crate::repeats::brackets;
use crate::signatures::{Clef, ClefKind, ClefSign};
use crate::systems::System;
use std::collections::BTreeMap;
use std::ops::Range;

/// Score of a single page.
pub fn to_musicxml(page: &Page) -> String {
    document_to_musicxml(&[page])
}

/// Score of consecutive pages. The ids of the notes, rests and measures begin with "p2-" on the second page and so on.
pub fn document_to_musicxml(pages: &[&Page]) -> String {
    let layout = Layout::new(pages);
    let mut writers: Vec<Writer> = pages.iter().map(|p| Writer::with_chords(p)).collect();
    for (i, writer) in writers.iter_mut().enumerate().skip(1) {
        writer.prefix = format!("p{}-", i + 1);
    }
    for (writer, own) in writers.iter_mut().zip(brackets(pages)) {
        writer.endings = own;
    }
    for i in 1..pages.len() {
        connect(&layout, pages, &mut writers, i);
        if let (Some(last), Some(first)) = (layout.staves[i - 1].last(), layout.staves[i].first())
            && let [before, writer] = &mut writers[i - 1..=i]
        {
            for lines in &layout.instruments {
                let lines: Vec<_> = lines.clone().map(|l| [last[l], first[l]]).collect();
                join([before, writer], &lines);
            }
        }
    }
    let count = layout.instruments.len();
    let parts: String = (0..count)
        .map(|p| {
            let lines = layout.instruments[p].clone();
            let clefs = lines.clone().map(|l| layout.lines[l].clef()).collect();
            let mut before = Before::with_clefs(clefs);
            let measures: String = writers
                .iter_mut()
                .zip(&layout.staves)
                .map(|(writer, systems)| {
                    let own: Vec<_> = systems.iter().map(|s| s[lines.clone()].to_vec()).collect();
                    writer.part(&own, &mut before, p == 0)
                })
                .collect();
            format!("<part id=\"P{}\">\n{measures}</part>\n", p + 1)
        })
        .collect();
    let names: String = layout
        .names(pages)
        .iter()
        .enumerate()
        .map(|(p, own)| {
            let p = p + 1;
            let name = match own {
                Some(name) => escape(name),
                None if count > 1 => format!("Part {p}"),
                None => String::new(),
            };
            format!("<score-part id=\"P{p}\"><part-name>{name}</part-name></score-part>\n")
        })
        .collect();
    let text = |own: fn(&Page) -> &String, open: &str, close: &str| {
        let found = pages.iter().map(|p| own(p)).find(|t| !t.is_empty());
        found.map_or_else(String::new, |t| format!("{open}{}{close}\n", escape(t)))
    };
    let title = text(|p| &p.titles.title, "<work><work-title>", "</work-title></work>");
    let composer = text(|p| &p.titles.composer, "<creator type=\"composer\">", "</creator>");
    let lyricist = text(|p| &p.titles.lyricist, "<creator type=\"lyricist\">", "</creator>");
    let arranger = text(|p| &p.titles.arranger, "<creator type=\"arranger\">", "</creator>");
    let texts = repeated(&pages.iter().map(|p| p.texts.as_slice()).collect::<Vec<_>>());
    let all = pages.iter().zip(&texts).flat_map(|(p, own)| p.texts.iter().zip(own));
    let all = all.filter(|(l, _)| l.kind == TextKind::Rights);
    let rights: Vec<&str> = all.map(|(_, text)| text.as_str()).collect();
    let rights = if rights.is_empty() {
        String::new()
    } else {
        format!("<rights>{}</rights>\n", escape(&rights.join("\n")))
    };
    let credits = credits(pages, &texts);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<score-partwise version=\"4.0\">\n\
         {title}<identification>{composer}{lyricist}{arranger}{rights}<encoding><software>segno</software></encoding></identification>\n{credits}\
         <part-list>\n{names}</part-list>\n{parts}</score-partwise>\n"
    )
}

/// Text of the pages that has no other place in MusicXML. The lines of a verse are one text. `texts`: see [`repeated`]
fn credits(pages: &[&Page], texts: &[Vec<String>]) -> String {
    let mut out = String::new();
    for (i, page) in pages.iter().enumerate() {
        let mut add = |kind: &str, text: &str| {
            let (page, text) = (i + 1, escape(text));
            out += &format!(
                "<credit page=\"{page}\"><credit-type>{kind}</credit-type><credit-words>{text}</credit-words></credit>\n"
            );
        };
        for (l, text) in page.texts.iter().zip(&texts[i]) {
            match l.kind {
                TextKind::Subtitle => add("subtitle", text),
                TextKind::Other => add("other", text),
                _ => (),
            }
        }
        let verses = page.texts.iter().filter(|l| l.kind == TextKind::Verse);
        let mut blocks: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
        for l in verses {
            blocks.entry(l.verse.unwrap_or(0)).or_default().push(&l.text);
        }
        for lines in blocks.values() {
            add("verse", &lines.join("\n"));
        }
    }
    out
}

/// Names of the instruments of a page, from the lines of text in front of their staves. Two voices on one staff have a line
/// each.
pub(crate) fn printed_names(page: &Page) -> Vec<String> {
    let layout = Layout::new(&[page]);
    let mut found: Vec<Vec<(usize, &TextLine)>> = vec![Vec::new(); layout.instruments.len()];
    for text in page.texts.iter().filter(|t| t.kind == TextKind::Name) {
        // The instrument whose staves are closest, with its system
        let mut nearest: Option<(f32, usize, usize)> = None;
        for (system, own) in layout.staves[0].iter().enumerate() {
            for (i, lines) in layout.instruments.iter().enumerate() {
                let staves: Vec<usize> = own[lines.clone()].iter().flatten().copied().collect();
                let (Some(&first), Some(&last)) = (staves.first(), staves.last()) else {
                    continue;
                };
                let y = |staff: usize, t: f32| page.staves[staff].y_at(t, page.staves[staff].x0);
                let far = (y(first, -2.0) - text.y).max(text.y - y(last, 2.0)).max(0.0);
                if nearest.is_none_or(|n| far < n.0) {
                    nearest = Some((far, i, system));
                }
            }
        }
        if let Some((_, i, system)) = nearest {
            found[i].push((system, text));
        }
    }
    let name = |mut lines: Vec<(usize, &TextLine)>| {
        lines.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.y.total_cmp(&b.1.y)));
        // They are often repeated.
        let first = lines.first().map(|l| l.0);
        let own = lines.iter().filter(|l| Some(l.0) == first);
        own.map(|l| l.1.text.as_str()).collect::<Vec<_>>().join("\n")
    };
    found.into_iter().map(name).collect()
}

/// Number of instruments of a page.
pub fn instruments(page: &Page) -> usize {
    Layout::new(&[page]).instruments.len()
}

/// What tells the staves of a system apart.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    clef: ClefSign,
    /// Is there text below its notes? Unknown for a staff without notes.
    sung: Option<bool>,
    /// Is it connected with the next one by barlines?
    joined: bool,
}

/// A line of the score: the looks of all staves that belong to it.
#[derive(Clone, Debug, Default)]
struct Line(Vec<Look>);

impl Line {
    fn clef(&self) -> ClefSign {
        let count = |c: ClefSign| self.0.iter().filter(|l| l.clef == c).count();
        // The first one if there are as many of another
        let best = self.0.iter().rev().map(|l| (count(l.clef), l.clef)).max_by_key(|c| c.0);
        best.map_or((ClefKind::G, -2, 0), |b| b.1)
    }

    /// Share of the staves for which `is` is true.
    fn share(&self, is: impl Fn(&Look) -> Option<bool>) -> Option<f32> {
        let all: Vec<bool> = self.0.iter().filter_map(is).collect();
        let yes = all.iter().filter(|&&b| b).count();
        (!all.is_empty()).then(|| yes as f32 / all.len() as f32)
    }
}

struct Layout {
    lines: Vec<Line>,
    /// Lines of each instrument.
    instruments: Vec<Range<usize>>,
    /// For each page and system the staff of each line, if there is one.
    staves: Vec<Vec<Vec<Option<usize>>>>,
}

impl Layout {
    fn new(pages: &[&Page]) -> Self {
        let own = |p: &Page| looks(&p.systems, &p.clefs, &p.heads, &p.lyrics);
        let looks = pages.iter().map(|p| own(p)).collect();
        Self::of(&pages.iter().map(|p| &p.systems[..]).collect::<Vec<_>>(), looks)
    }

    fn of(pages: &[&[System]], looks: Vec<Vec<Vec<Look>>>) -> Self {
        let all = || looks.iter().flatten();
        // Lines of text or empty staves are no systems.
        let playing = |s: &&Vec<Look>| s.iter().any(|l| l.sung.is_some());
        let size = all().filter(playing).map(Vec::len).max();
        let size = size.or(all().map(Vec::len).max()).unwrap_or(0);
        let largest: Vec<&Vec<Look>> = all().filter(|s| s.len() == size).collect();
        // The most frequent one of them, so that a misread clef does no harm.
        let shape = |s: &[Look]| s.iter().map(|l| (l.clef, l.joined)).collect::<Vec<_>>();
        let frequent = |s: &&&Vec<Look>| largest.iter().filter(|o| shape(o) == shape(s)).count();
        let model = largest.iter().rev().max_by_key(frequent);
        let mut lines: Vec<Line> = model.map_or(Vec::new(), |m| m.iter().map(|l| Line(vec![*l])).collect());
        // Then all systems tell what the lines look like.
        for _ in 0..2 {
            let mut next = vec![Line::default(); lines.len()];
            for system in all().filter(playing).filter(|s| s.len() <= size) {
                for (look, line) in system.iter().zip(place(system, &lines)) {
                    next[line].0.push(*look);
                }
            }
            for (new, old) in next.iter_mut().zip(&lines) {
                if new.0.is_empty() {
                    new.0.clone_from(&old.0);
                }
            }
            lines = next;
        }
        let staves = pages
            .iter()
            .zip(&looks)
            .map(|(systems, looks)| {
                let systems = systems.iter().zip(looks);
                systems
                    .map(|(system, looks)| {
                        let mut own = vec![None; lines.len()];
                        for (staff, line) in system.staves.clone().zip(place(looks, &lines)) {
                            own[line] = Some(staff);
                        }
                        own
                    })
                    .collect()
            })
            .collect();
        let mut instruments: Vec<Range<usize>> = Vec::new();
        for i in 0..lines.len() {
            match instruments.last_mut() {
                Some(last) if is_joined(&lines[i - 1]) => last.end = i + 1,
                _ => instruments.push(i..i + 1),
            }
        }
        Self {
            lines,
            instruments,
            staves,
        }
    }

    /// Names of the instruments. Each page has its own ones, given in the order of the instruments on it.
    fn names(&self, pages: &[&Page]) -> Vec<Option<String>> {
        let mut out: Vec<Option<String>> = vec![None; self.instruments.len()];
        let mut printed: Vec<(usize, String)> = Vec::new();
        for (page, systems) in pages.iter().zip(&self.staves) {
            if page.titles.parts.iter().all(String::is_empty) {
                continue;
            }
            let own = Layout::new(&[page]);
            let found = printed_names(page);
            for (k, (name, lines)) in page.titles.parts.iter().zip(&own.instruments).enumerate() {
                // The same staff in the whole score
                let mut both = own.staves[0].iter().zip(systems);
                let line = both.find_map(|(here, there)| {
                    let staff = here[lines.clone()].iter().flatten().next()?;
                    there.iter().position(|s| s.as_ref() == Some(staff))
                });
                let place = line.and_then(|l| self.instruments.iter().position(|i| i.contains(&l)));
                match place.filter(|_| !name.is_empty()) {
                    Some(place) if found.get(k) == Some(name) => printed.push((place, name.clone())),
                    Some(place) => {
                        out[place].get_or_insert_with(|| name.clone());
                    }
                    None => (),
                }
            }
        }
        // What was typed goes first, on whatever page.
        for (place, name) in printed {
            out[place].get_or_insert(name);
        }
        out
    }
}

/// Is a line played by the same instrument as the next one?
fn is_joined(line: &Line) -> bool {
    line.share(|l| Some(l.joined)).is_some_and(|share| share > 0.5)
}

/// Looks of the staves of each system.
fn looks(systems: &[System], clefs: &[Clef], heads: &[NoteHead], lyrics: &[Syllable]) -> Vec<Vec<Look>> {
    let look = |system: &System, i: usize| {
        let played = heads.iter().any(|h| h.staff == i);
        let sung = lyrics.iter().any(|s| s.head.is_some_and(|h| heads[h].staff == i));
        let part = system.parts.iter().find(|p| p.contains(&i));
        Look {
            clef: clefs[i].sign(),
            sung: played.then_some(sung),
            joined: part.is_some_and(|p| p.contains(&(i + 1))),
        }
    };
    systems
        .iter()
        .map(|s| s.staves.clone().map(|i| look(s, i)).collect())
        .collect()
}

/// For each system of a page the staff of each line of the score, if there is one.
pub(crate) fn lines(systems: &[System], clefs: &[Clef], heads: &[NoteHead]) -> Vec<Vec<Option<usize>>> {
    let mut layout = Layout::of(&[systems], vec![looks(systems, clefs, heads, &[])]);
    layout.staves.swap_remove(0)
}

/// Finds the line of each staff of a system: the cheapest way to leave out the lines that are too many.
fn place(system: &[Look], lines: &[Line]) -> Vec<usize> {
    /// Another clef, less for instruments: the left hand often plays in the treble clef
    const CLEF: (f32, f32) = (1.0, 0.5);
    const SUNG: f32 = 0.6;
    /// Two staves that are played by one instrument, or that are not
    const APART: f32 = 1.5;
    const TOGETHER: f32 = 0.4;
    /// Singers from the top, instruments from the bottom, if there is nothing else to tell
    const ORDER: f32 = 0.01;
    let (n, m) = (system.len(), lines.len());
    if n >= m {
        return (0..n.min(m)).collect();
    }
    let own = |s: usize, l: usize| {
        let sung = lines[l].share(|look| look.sung);
        let is_sung = system[s].sung.map(|b| b as u8 as f32);
        let differs = sung.zip(is_sung).map_or(0.0, |(a, b)| (a - b).abs());
        let sings = is_sung.or(sung).unwrap_or(0.0) > 0.5;
        let clef = if system[s].clef == lines[l].clef() {
            0.0
        } else if sings {
            CLEF.0
        } else {
            CLEF.1
        };
        let order = if sings { l } else { m - 1 - l };
        clef + SUNG * differs + ORDER * order as f32
    };
    // Cost of the first staves if the last one of them belongs to line `l`, and the line before it
    let mut best: Vec<Vec<(f32, usize)>> = vec![(0..m).map(|l| (own(0, l), 0)).collect()];
    for s in 1..n {
        let row = (0..m)
            .map(|l| {
                let from = (0..l).map(|k| {
                    let together = k + 1 == l && is_joined(&lines[k]);
                    let step = match (system[s - 1].joined, together) {
                        (true, false) => APART,
                        (false, true) => TOGETHER,
                        _ => 0.0,
                    };
                    (best[s - 1][k].0 + step, k)
                });
                let from = from.min_by(|a, b| a.0.total_cmp(&b.0));
                from.map_or((f32::INFINITY, 0), |(cost, k)| (cost + own(s, l), k))
            })
            .collect();
        best.push(row);
    }
    let mut out = vec![0; n];
    let last = (0..m).min_by(|&a, &b| best[n - 1][a].0.total_cmp(&best[n - 1][b].0));
    out[n - 1] = last.unwrap_or(0);
    for s in (1..n).rev() {
        out[s - 1] = best[s][out[s]].1;
    }
    out
}

/// Joins the curves that leave page `i - 1` with those that begin on the left of page `i`.
fn connect(layout: &Layout, pages: &[&Page], writers: &mut [Writer], i: usize) {
    /// Largest distance of both ends from their notes in staff spacings
    const NEAR: f32 = 3.0;
    let line = |page: usize, staff: usize| {
        let systems = &layout.staves[page];
        let mut lines = systems.iter().filter_map(|s| s.iter().position(|l| *l == Some(staff)));
        lines.next()
    };
    let half = |page: usize, leaves: bool| {
        // Within the page, there are only those that begin behind a jump.
        let first = layout.staves[page].first();
        let on_edge = move |c: &&OpenCurve| leaves || first.is_none_or(|f| f.contains(&Some(c.staff)));
        let own = pages[page]
            .open_curves
            .iter()
            .filter(move |c| c.leaves == leaves)
            .filter(on_edge);
        own.map(move |c| (line(page, c.staff), c))
    };
    let mut ends: Vec<(Option<usize>, &OpenCurve)> = half(i, false).collect();
    // Numbers of slurs that begin or end on both sides of the break are not used again.
    let taken = writers[i - 1].slurs.iter().chain(&writers[i].slurs).copied().max();
    let mut number = taken.unwrap_or(0);
    for (own, a) in half(i - 1, true) {
        let same = |e: &(Option<usize>, &OpenCurve)| e.0 == own && e.1.above == a.above;
        // Of several ones the closest in height
        let height = |page: usize, c: &OpenCurve| {
            let edge = if c.leaves { c.points.last() } else { c.points.first() };
            let staff = &pages[page].staves[c.staff];
            edge.map_or(0.0, |p| (p.1 - staff.center_y(p.0)) / staff.spacing_at(p.0))
        };
        let far = |e: &OpenCurve| (height(i, e) - height(i - 1, a)).abs();
        let fitting = (0..ends.len()).filter(|&k| same(&ends[k]));
        let Some(k) = fitting.min_by(|&k, &l| far(ends[k].1).total_cmp(&far(ends[l].1))) else {
            continue;
        };
        let b = ends.swap_remove(k).1;
        let sound = |page: usize, h: usize| writers[page].sounds[h];
        let pairs = a.heads.iter().flat_map(|x| b.heads.iter().map(move |y| (x, y)));
        let equal = pairs.filter(|(x, y)| {
            let other = pages[i].heads[y.0].accidental.is_some();
            sound(i - 1, x.0).pitch == sound(i, y.0).pitch && (!other || sound(i - 1, x.0).alter == sound(i, y.0).alter)
        });
        let tied = equal
            .map(|(x, y)| (x.1 + y.1, x.0, y.0))
            .min_by(|p, q| p.0.total_cmp(&q.0));
        let tied = tied.filter(|t| a.next && b.next && t.0 < NEAR);
        let outer = |heads: &[(usize, f32)]| if a.above { heads.last() } else { heads.first() }.map(|h| h.0);
        let ends = tied.map(|t| (t.1, t.2)).or(outer(&a.heads).zip(outer(&b.heads)));
        let Some((from, to)) = ends else {
            continue;
        };
        if tied.is_some() {
            // It keeps its accidental, which is not printed again.
            writers[i].sounds[to].alter = writers[i - 1].sounds[from].alter;
        } else {
            number += 1;
        }
        let crossing = |head, starts| Crossing {
            head,
            tie: tied.is_some(),
            above: a.above,
            starts,
            number,
        };
        writers[i - 1].crossings.push(crossing(from, true));
        writers[i].crossings.push(crossing(to, false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "G" and "F" for the clefs, "=" for connected staves, small letters for staves with text.
    fn system(text: &str) -> Vec<Look> {
        let mut out: Vec<Look> = Vec::new();
        for c in text.chars() {
            match (c, out.last_mut()) {
                ('=', Some(last)) => last.joined = true,
                _ => out.push(Look {
                    clef: if c.eq_ignore_ascii_case(&'g') {
                        (ClefKind::G, -2, 0)
                    } else {
                        (ClefKind::F, 2, 0)
                    },
                    sung: Some(c.is_lowercase()),
                    joined: false,
                }),
            }
        }
        out
    }

    fn lines(text: &str) -> Vec<Line> {
        system(text).into_iter().map(|l| Line(vec![l])).collect()
    }

    #[test]
    fn staves_find_their_lines() {
        let duet = lines("gfG=F");
        assert_eq!(place(&system("G=F"), &duet), [2, 3]);
        assert_eq!(place(&system("gG=G"), &duet), [0, 2, 3]);
        assert_eq!(place(&system("fG=F"), &duet), [1, 2, 3]);
        assert_eq!(place(&system("gfG=F"), &duet), [0, 1, 2, 3]);
        // A soloist, a choir and a piano without barlines between its staves
        let choir = lines("ggggfGF");
        assert_eq!(place(&system("gGF"), &choir), [0, 5, 6]);
        assert_eq!(place(&system("gf"), &choir), [0, 4]);
        assert_eq!(place(&system("G=F"), &choir), [5, 6]);
    }
}

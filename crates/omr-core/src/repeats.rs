//! Everything above and below the lines that tells in which order the measures are played.

use crate::barlines::Barline;
use crate::chords::ChordSymbol;
use crate::da_capo::detect_da_capo;
use crate::dynamics::Dynamic;
use crate::endings::{Ending, choose_brackets, find_brackets};
use crate::jumps::{Jump, JumpKind, Until, detect_jumps};
use crate::margin::{Margin, Margins};
use crate::pedals::{PedalLine, detect_pedal_lines, detect_pedals};
use crate::recognize::Page;
use crate::rhythm::WHOLE;
use crate::signatures::Clef;
use crate::symbols::CleanStaff;
use crate::systems::System;
use image::GrayImage;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Repeats {
    pub endings: Vec<Ending>,
    pub jumps: Vec<Jump>,
    /// Marks for the pedal
    pub pedals: Vec<Dynamic>,
    /// Brackets for it
    pub pedal_lines: Vec<PedalLine>,
    /// Short lines that are brackets if the right word follows, see [`crate::pedals::hooks_before_simile`]
    pub pedal_hooks: Vec<PedalLine>,
}

impl Repeats {
    /// Everything that looks like it, and the paper on which it was searched. The measures are not known yet, see
    /// [`Repeats::assign`].
    pub fn detect(
        level: &GrayImage,
        views: &[CleanStaff],
        systems: &[System],
        clefs: &[Clef],
    ) -> (Self, Option<Margins>) {
        // Handwriting has no fixed shapes, but one instruction has a typical outline.
        if views.iter().any(|v| v.written) {
            let found = Self {
                endings: Vec::new(),
                jumps: detect_da_capo(level, views, systems),
                pedals: Vec::new(),
                pedal_lines: Vec::new(),
                pedal_hooks: Vec::new(),
            };
            return (found, None);
        }
        let paper = Margins::new(level, views, systems, None);
        let (pedal_lines, pedal_hooks) = detect_pedal_lines(&with_staff(&paper), views, systems);
        let found = Self {
            endings: find_brackets(&paper.above, views, clefs),
            jumps: detect_jumps(&paper.above, &paper.below, views, systems),
            pedals: detect_pedals(&with_staff(&paper), views),
            pedal_lines,
            pedal_hooks,
        };
        (found, Some(paper))
    }

    pub fn assign(&mut self, views: &[CleanStaff], systems: &[System], barlines: &[Barline]) {
        self.endings = choose_brackets(&self.endings, views, systems, barlines);
        self.jumps.iter_mut().for_each(|j| j.assign(views, barlines));
    }

    /// A few letters like "F#m" can look like a word. They are a chord symbol if that explains all of them better.
    pub fn remove_chords(&mut self, chords: &[ChordSymbol]) {
        const COVERED: f32 = 0.8;
        self.jumps.retain(|j| {
            let whole = |c: &ChordSymbol| c.half_width > COVERED * j.half_width && j.contains(c.x, c.y);
            !chords.iter().any(|c| whole(c) && c.score > j.score)
        });
    }

    /// Is the point on a sign, a word or a number?
    pub fn contains(&self, x: f32, y: f32) -> bool {
        let label = |e: &Ending| {
            let [u, v, w, h] = e.label;
            (x - u).abs() <= w && (y - v).abs() <= h
        };
        self.jumps.iter().any(|j| j.contains(x, y)) || self.endings.iter().any(label)
    }

    /// Letters and numbers that are no chord symbols. They hide the same places from the lyrics.
    pub fn as_text(&self) -> Vec<ChordSymbol> {
        let text = |staff: usize, [x, y, half_width, half_height]: [f32; 4]| ChordSymbol {
            staff,
            text: String::new(),
            left: x - half_width,
            x,
            y,
            half_width,
            half_height,
            score: 1.0,
            on: None,
            added: false,
        };
        let pedals = self.pedals.iter();
        let pedals = pedals.map(|d| (d.staff, [d.x, d.y, d.half_width, d.half_height]));
        let jumps = self
            .jumps
            .iter()
            .map(|j| (j.staff, [j.x, j.y, j.half_width, j.half_height]));
        let labels = self.endings.iter().map(|e| (e.staff, e.label));
        jumps
            .chain(labels)
            .chain(pedals)
            .map(|(staff, place)| text(staff, place))
            .collect()
    }
}

/// The paper beside the staves with the staff above it. There is none above the first one.
fn with_staff(paper: &Margins) -> Vec<(&Margin, usize)> {
    let above = paper.above.iter().map(|m| (m, m.staff.saturating_sub(1)));
    above.chain(paper.below.iter().map(|m| (m, m.staff))).collect()
}

/// An ending in MusicXML begins or stops at this measure.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bracket {
    pub system: usize,
    pub measure: usize,
    begins: String,
    stops: String,
}

impl Bracket {
    pub fn join(&self, (begins, stops): (String, String)) -> (String, String) {
        (begins + &self.begins, stops + &self.stops)
    }
}

/// The endings of each page. Those that go on in the next line or on the next page are one in MusicXML.
pub(crate) fn brackets(pages: &[&Page]) -> Vec<Vec<Bracket>> {
    let system = |p: &Page, e: &Ending| p.systems.iter().position(|s| s.staves.contains(&e.staff)).unwrap_or(0);
    let mut all: Vec<(usize, usize, &Ending)> = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let first = all.len();
        all.extend(page.endings.iter().map(|e| (i, system(page, e), e)));
        all[first..].sort_by_key(|(_, system, e)| (*system, e.first));
    }
    // All lines before, so that only those of neighboring ones belong together.
    let line = |&(page, system, _): &(usize, usize, &Ending)| {
        pages[..page].iter().map(|p| p.systems.len()).sum::<usize>() + system
    };
    let goes_on = |k: usize| {
        let next = all.get(k + 1);
        next.is_some_and(|n| !all[k].2.closed && !n.2.begins && line(n) == line(&all[k]) + 1)
    };
    let mut out = vec![Vec::new(); pages.len()];
    let mut numbers: Vec<u32> = Vec::new();
    for (k, &(page, system, e)) in all.iter().enumerate() {
        let start = k == 0 || !goes_on(k - 1);
        if start {
            // Without its beginning, only the next one tells the numbers.
            let next = all.get(k + 1).and_then(|n| n.2.numbers.first());
            numbers = match (&e.numbers[..], next) {
                ([], Some(&n)) if n > 1 => (1..n).collect(),
                ([], _) => vec![1],
                (own, _) => own.to_vec(),
            };
        }
        let text = numbers.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
        let tag = |kind: &str| format!("<ending number=\"{text}\" type=\"{kind}\"/>");
        let own: &mut Vec<Bracket> = &mut out[page];
        if start {
            own.push(Bracket {
                system,
                measure: e.first,
                begins: tag("start"),
                stops: String::new(),
            });
        }
        if !goes_on(k) {
            own.push(Bracket {
                system,
                measure: e.last,
                begins: String::new(),
                stops: tag(if e.closed { "stop" } else { "discontinue" }),
            });
        }
    }
    out
}

/// Directions for a sign or for words. `length`: of the measure
pub(crate) fn jump_xml(jump: &Jump, id: &str, staff: usize, length: u32) -> String {
    let place = if jump.below { "below" } else { "above" };
    let direction = |content: &str, before_end: u32, sound: &str| {
        let offset = match before_end.min(length) as i32 {
            0 => String::new(),
            n => format!("<offset>-{n}</offset>"),
        };
        format!(
            "<direction placement=\"{place}\"><direction-type>{content}</direction-type>{offset}<staff>{staff}</staff>{sound}</direction>\n"
        )
    };
    let words = |before_end: u32, sound: &str| {
        let text = jump.kind.text();
        direction(
            &format!("<words font-style=\"italic\">{text}</words>"),
            before_end,
            sound,
        )
    };
    const QUARTER: u32 = WHOLE / 4;
    let until = |u: Until| if u == Until::End { 2 * QUARTER } else { 3 * QUARTER };
    match jump.kind {
        JumpKind::Segno => direction(&format!("<segno id=\"{id}\"/>"), 0, "<sound segno=\"segno\"/>"),
        JumpKind::Coda => direction(&format!("<coda id=\"{id}\"/>"), 0, "<sound coda=\"coda\"/>"),
        JumpKind::ToCoda => {
            words(5 * QUARTER / 2, "")
                + &direction(&format!("<coda id=\"{id}\"/>"), QUARTER, "<sound tocoda=\"coda\"/>")
        }
        JumpKind::Fine => words(3 * QUARTER / 2, "<sound fine=\"yes\"/>"),
        JumpKind::DaCapo(u) => words(until(u), "<sound dacapo=\"yes\"/>"),
        JumpKind::DalSegno(u) => words(until(u), "<sound dalsegno=\"segno\"/>"),
    }
}

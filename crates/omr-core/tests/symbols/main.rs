//! Measures all symbols except the staves against the ground truth, with a single recognition per page.

mod beams;
mod blurred;
mod chords;
mod lyrics;
mod pages;

use omr_core::corrections::Change;
use omr_core::{
    Accidental, AccidentalKind, Articulation, ArticulationKind, Barline, BarlineKind, ClefKind, Corrections, Curve,
    CurveKind, Dynamic, Fit, Grace, Hairpin, HairpinKind, HeadKind, NoteHead, Recognizer, Rest, Staff, recognize,
    to_musicxml,
};
use omr_testkit::parallel::parallel;
use omr_testkit::score::{self, difference, notes};
use omr_testkit::{
    CASES, FIXTURES, HARDER, Page, TruthBar, TruthBarline, TruthCurve, TruthCurveKind, TruthGrace, TruthHead,
    TruthKind, TruthSign, load, load_drafts, load_real, println,
};

#[derive(Default)]
struct Score {
    truth: usize,
    found: usize,
    /// Head in the right place with the right step.
    correct: usize,
    /// Of these, filled/half/whole is right too.
    kind: usize,
    /// Missing and spurious accidentals; one with the wrong kind or step counts as both.
    accidental_errors: usize,
    /// The same for rests; wrong value or dots count as both too.
    rest_errors: usize,
    /// Missing, spurious and misclassified barlines and dynamics.
    barline_errors: usize,
    dynamics_errors: usize,
    hairpin_errors: usize,
    arpeggio_errors: (usize, usize),
    /// Missing articulations, and those that are spurious or at the wrong note.
    articulation_errors: (usize, usize),
    /// Length of the measures in 768ths of a whole note, and measures reported as wrong.
    length: Option<u32>,
    wrong_measures: usize,
    /// Heads with a wrong note value or number of dots, or mistaken for a grace note.
    wrong_values: usize,
    /// Wrong clefs, keys and time signatures.
    signature_errors: usize,
    /// Notes and rests of the original score that are missing in the MusicXML output (with staff, onset, duration
    /// and sounding pitch), as a share of all.
    score_missing: f32,
    /// Missing and spurious ties and slurs.
    curve_errors: (usize, usize),
}

impl Score {
    /// Is the rhythm check right about the length, and silent if all notes and rests are right?
    fn rhythm_ok(&self, length: u32) -> bool {
        let perfect =
            self.correct == self.truth && self.found == self.truth && self.wrong_values + self.rest_errors == 0;
        self.length == Some(length) && !(perfect && self.wrong_measures > 0)
    }
    fn recall(&self) -> f32 {
        self.correct as f32 / self.truth as f32
    }
    fn precision(&self) -> f32 {
        self.correct as f32 / self.found.max(1) as f32
    }
    fn kinds(&self) -> f32 {
        self.kind as f32 / self.correct.max(1) as f32
    }
    /// Share of the found heads with the right note value and dots.
    fn values(&self) -> f32 {
        1.0 - self.wrong_values as f32 / self.correct.max(1) as f32
    }
}

fn same_kind(t: TruthKind, k: HeadKind) -> bool {
    matches!(
        (t, k),
        (TruthKind::Filled, HeadKind::Filled)
            | (TruthKind::Hollow, HeadKind::Hollow)
            | (TruthKind::Whole, HeadKind::Whole)
    )
}

fn truth_grace(g: Grace) -> TruthGrace {
    match g {
        Grace::Plain => TruthGrace::Plain,
        Grace::Slash => TruthGrace::Slash,
    }
}

fn same_bar(t: TruthBar, k: BarlineKind) -> bool {
    matches!(
        (t, k),
        (TruthBar::Single, BarlineKind::Single)
            | (TruthBar::Double, BarlineKind::Double)
            | (TruthBar::Final, BarlineKind::Final)
            | (TruthBar::RepeatStart, BarlineKind::RepeatStart)
            | (TruthBar::RepeatEnd, BarlineKind::RepeatEnd)
    )
}

/// Missing, spurious and misclassified barlines.
fn barline_errors(label: &str, page: &Page, staves: &[Staff], mut found: Vec<Barline>) -> usize {
    let (mut missed, mut wrong): (Vec<&TruthBarline>, Vec<(&TruthBarline, BarlineKind)>) = Default::default();
    for t in &page.barlines {
        let s = staves[t.staff].spacing_at(t.x);
        match found
            .iter()
            .position(|b| b.staff == t.staff && (b.x - t.x).abs() < 0.5 * s)
        {
            Some(i) => {
                let b = found.swap_remove(i);
                if !same_bar(t.kind, b.kind) {
                    wrong.push((t, b.kind));
                }
            }
            None => missed.push(t),
        }
    }
    println!(
        "{label:32} {} barlines: {} missing, {} spurious, {} wrong kind",
        page.barlines.len(),
        missed.len(),
        found.len(),
        wrong.len()
    );
    missed.iter().for_each(|t| println!("   no bar   {t:?}"));
    found.iter().for_each(|b| println!("   bad bar  {b:?}"));
    wrong.iter().for_each(|w| println!("   bar kind {w:?}"));
    missed.len() + found.len() + wrong.len()
}

/// Missing and spurious marks; a wrong mark counts as both.
fn dynamics_errors(label: &str, page: &Page, mut found: Vec<Dynamic>, s: f32) -> usize {
    let reach = if page.exact { (0.8, 0.8) } else { (4.5, 12.0) };
    let mut missed = Vec::new();
    for t in &page.dynamics {
        let near = |x: f32, y: f32| (x - t.x).abs() < reach.0 * s && (y - t.y).abs() < reach.1 * s;
        match found.iter().position(|d| d.mark == t.mark && near(d.x, d.y)) {
            Some(i) => drop(found.swap_remove(i)),
            None => missed.push(t),
        }
    }
    println!(
        "{label:32} {} dynamics: {} missing, {} spurious",
        page.dynamics.len(),
        missed.len(),
        found.len()
    );
    missed.iter().for_each(|t| println!("   no mark  {t:?}"));
    found.iter().for_each(|d| println!("   bad mark {d:?}"));
    missed.len() + found.len()
}

/// Kinds of all hairpins in a score, in their order.
fn wedges(musicxml: &str) -> Vec<&str> {
    let all = musicxml
        .split("<wedge type=\"")
        .skip(1)
        .filter_map(|w| w.split('"').next());
    all.collect()
}

/// Missing and spurious hairpins.
fn hairpin_errors(label: &str, page: &Page, result: &omr_core::Page, s: f32) -> usize {
    let mut found = result.hairpins.clone();
    let (truth, output) = (wedges(&page.musicxml), to_musicxml(result));
    // The place of the hairpins on real pages is not known, only their order.
    if !page.exact {
        let same = truth == wedges(&output);
        println!("{label:32} {} hairpins, all right: {same}", truth.len() / 2);
        return !same as usize;
    }
    let mut missed = Vec::new();
    for t in &page.hairpins {
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1.2 * s && (a.1 - b.1).abs() < 0.6 * s;
        let kind = |h: &Hairpin| (h.kind == HairpinKind::Crescendo) == t.opens;
        match found
            .iter()
            .position(|h| kind(h) && near(h.from, t.from) && near(h.to, t.to))
        {
            Some(i) => drop(found.swap_remove(i)),
            None => missed.push(t),
        }
    }
    let (n, missing, spurious) = (page.hairpins.len(), missed.len(), found.len());
    println!("{label:32} {n} hairpins: {missing} missing, {spurious} spurious");
    missed.iter().for_each(|t| println!("   no hairpin  {t:?}"));
    found.iter().for_each(|h| println!("   bad hairpin {h:?}"));
    missing + spurious
}

fn articulation_name(kind: ArticulationKind) -> &'static str {
    match kind {
        ArticulationKind::Staccato => "staccato",
        ArticulationKind::Tenuto => "tenuto",
        ArticulationKind::Accent => "accent",
        ArticulationKind::Marcato => "marcato",
        ArticulationKind::Fermata => "fermata",
        ArticulationKind::Arpeggio => "arpeggio",
        ArticulationKind::Trill => "trill",
        ArticulationKind::Tremolo => "tremolo",
        ArticulationKind::Bracket => "bracket",
    }
}

/// The articulations and fermatas of a score, each with the lowest pitch and the staff of its chord, in a fixed order.
fn marked_notes(musicxml: &str) -> Vec<String> {
    const TAGS: [&str; 5] = ["staccato", "tenuto", "accent", "strong-accent", "fermata"];
    let inner = |note: &str, tag: &str| -> String {
        let from = note.split(&format!("<{tag}>")).nth(1);
        from.and_then(|t| t.split('<').next()).unwrap_or("").to_string()
    };
    let has = |note: &str, tag: &str| {
        let open = format!("<{tag}");
        let mut rest = note.split(&open).skip(1);
        rest.any(|r| r.starts_with([' ', '/', '>']))
    };
    let mut out: Vec<String> = Vec::new();
    for note in musicxml.split("<note").skip(1) {
        let place = ["step", "octave", "staff"].map(|f| inner(note, f)).join(" ");
        out.extend(TAGS.iter().filter(|t| has(note, t)).map(|t| format!("{t} {place}")));
    }
    out.sort();
    out
}

/// Missing and spurious articulations and fermatas.
fn articulation_errors(label: &str, page: &Page, result: &omr_core::Page, s: f32) -> (usize, usize) {
    let mut found = result.articulations.clone();
    // Their place is not part of the truth.
    found.retain(|a| {
        page.exact
            && !matches!(
                a.kind,
                ArticulationKind::Arpeggio
                    | ArticulationKind::Trill
                    | ArticulationKind::Tremolo
                    | ArticulationKind::Bracket
            )
    });
    if !page.exact {
        // On real pages, only the fermatas are part of the transcription, and only their order is known.
        let count = |xml: &str| xml.matches("<fermata").count();
        let (truth, output) = (count(&page.musicxml), count(&to_musicxml(result)));
        println!("{label:32} {truth} fermatas, {output} found");
        return (truth.saturating_sub(output), output.saturating_sub(truth));
    }
    let mut missed = Vec::new();
    for t in &page.articulations {
        let near = |a: &Articulation| (a.x - t.x).abs() < 0.5 * s && (a.y - t.y).abs() < 0.5 * s;
        match found
            .iter()
            .position(|a| articulation_name(a.kind) == t.kind && near(a))
        {
            Some(i) => drop(found.swap_remove(i)),
            None => missed.push(t),
        }
    }
    let (n, missing, spurious) = (page.articulations.len(), missed.len(), found.len());
    println!("{label:32} {n} articulations: {missing} missing, {spurious} spurious");
    missed.iter().for_each(|t| println!("   no mark  {t:?}"));
    found.iter().for_each(|a| println!("   bad mark {a:?}"));
    // Every mark that was found has to be at the right note.
    let same = {
        let mut truth = marked_notes(&page.musicxml);
        let output = marked_notes(&to_musicxml(result));
        let taken = output
            .iter()
            .filter_map(|o| truth.iter().position(|t| t == o).map(|i| truth.swap_remove(i)));
        spurious > 0 || taken.count() == output.len()
    };
    if !same {
        println!("{label:32} articulations at wrong notes");
    }
    (missing, spurious + !same as usize)
}

/// Notes with an arpeggio that are missing or spurious.
fn arpeggio_errors(label: &str, page: &Page, result: &omr_core::Page) -> (usize, usize) {
    let mut missed = arpeggios(&page.musicxml);
    let truth = missed.len();
    let mut spurious = arpeggios(&to_musicxml(result));
    spurious.retain(|o| match missed.iter().position(|t| t == o) {
        Some(i) => {
            missed.swap_remove(i);
            false
        }
        None => true,
    });
    if truth + spurious.len() > 0 {
        println!(
            "{label:32} {truth} notes with arpeggios: {} missing, {} spurious",
            missed.len(),
            spurious.len()
        );
        println!("   missing {missed:?}, spurious {spurious:?}");
    }
    (missed.len(), spurious.len())
}

/// Measure, pitch and staff of all notes with an arpeggio.
fn arpeggios(musicxml: &str) -> Vec<String> {
    let inner = |note: &str, tag: &str| -> String {
        let from = note.split(&format!("<{tag}>")).nth(1);
        from.and_then(|t| t.split('<').next()).unwrap_or("").to_string()
    };
    let mut out = Vec::new();
    for (m, measure) in musicxml.split("<measure ").skip(1).enumerate() {
        let own = measure.split("<note").skip(1);
        let own = own.filter(|n| n.contains("<arpeggiate"));
        out.extend(own.map(|n| format!("{m} {}", ["step", "octave", "staff"].map(|f| inner(n, f)).join(" "))));
    }
    out
}

/// Missing and spurious accidentals.
fn accidental_errors(label: &str, page: &Page, mut found: Vec<Accidental>, s: f32) -> usize {
    // On real pages, only the note to the right of the sign is known.
    let reach = if page.exact { -0.5 * s..0.5 * s } else { -9.0 * s..0.0 };
    let mut missed = Vec::new();
    for t in &page.accidentals {
        let kind = match t.kind {
            TruthSign::Flat => AccidentalKind::Flat,
            TruthSign::Natural => AccidentalKind::Natural,
            TruthSign::Sharp => AccidentalKind::Sharp,
        };
        let same =
            |a: &Accidental| a.staff == t.staff && a.step == t.step && a.kind == kind && reach.contains(&(a.x - t.x));
        match found.iter().position(same) {
            Some(i) => drop(found.swap_remove(i)),
            None => missed.push(t),
        }
    }
    let (n, missing, spurious) = (page.accidentals.len(), missed.len(), found.len());
    println!("{label:32} {n} accidentals: {missing} missing, {spurious} spurious");
    if std::env::var_os("OMR_VERBOSE").is_some() {
        missed.iter().for_each(|t| println!("   no sign  {t:?}"));
        found.iter().for_each(|a| println!("   bad sign {a:?}"));
    }
    missing + spurious
}

fn rest_errors(label: &str, page: &Page, mut found: Vec<Rest>, s: f32) -> usize {
    // On real pages, the position is only known roughly.
    let reach = if page.exact { 0.6 } else { 2.5 } * s;
    let mut missed = Vec::new();
    for t in &page.rests {
        let same = |r: &Rest| {
            let near = (r.x - t.x).abs() < reach && (r.y - t.y).abs() < reach;
            r.staff == t.staff && (r.value, r.dots) == (t.value, t.dots) && near
        };
        match found.iter().position(same) {
            Some(i) => drop(found.swap_remove(i)),
            None => missed.push(t),
        }
    }
    let (n, missing, spurious) = (page.rests.len(), missed.len(), found.len());
    println!("{label:32} {n} rests: {missing} missing, {spurious} spurious");
    if std::env::var_os("OMR_VERBOSE").is_some() {
        missed.iter().for_each(|t| println!("   no rest  {t:?}"));
        found.iter().for_each(|r| println!("   bad rest {r:?}"));
    }
    missing + spurious
}

/// Staves, clefs, keys or time signature that differ from the printed ones.
fn signature_errors(label: &str, page: &Page, result: &omr_core::Page) -> usize {
    let truth = &page.signature;
    let clef = |i: usize| match truth.clefs[i % truth.clefs.len()].as_str() {
        "G" => ClefKind::G,
        "F" => ClefKind::F,
        _ => ClefKind::C,
    };
    let clefs = result.clefs.iter().filter(|c| c.kind != clef(c.staff)).count();
    let keys = result.keys.iter().filter(|&&k| k != truth.fifths).count();
    let meter = result.meter.as_ref().map(|m| (m.beats, m.beat_type));
    let systems = result
        .systems
        .iter()
        .filter(|s| s.staves.len() != truth.clefs.len())
        .count();
    let errors = clefs + keys + systems + (meter != Some((truth.beats, truth.beat_type))) as usize;
    println!("{label:32} signatures: {clefs} wrong clefs, {keys} wrong keys, {systems} wrong systems, meter {meter:?}");
    errors
}

/// Share of the original notes and rests that are missing in the MusicXML output.
fn score_missing(label: &str, page: &Page, result: &omr_core::Page) -> f32 {
    let mut truth = notes(&page.musicxml);
    truth.retain(|n| n.measure < page.measures);
    let (missing, extra) = difference(&truth, &notes(&to_musicxml(result)));
    println!(
        "{label:32} score: {} of {} notes missing, {} extra",
        missing.len(),
        truth.len(),
        extra.len()
    );
    if std::env::var_os("OMR_VERBOSE").is_some() {
        missing.iter().for_each(|n| println!("   no note  {n:?}"));
        extra.iter().for_each(|n| println!("   bad note {n:?}"));
    }
    missing.len() as f32 / truth.len() as f32
}

/// Missing and spurious curves; one with the wrong notes, side or kind counts as both.
fn curve_errors(label: &str, page: &Page, result: &omr_core::Page) -> (usize, usize) {
    let mut found = result.curves.clone();
    let head = |i: usize| &result.heads[i];
    // The index of the head within a chord does not matter for slurs.
    let at = |truth: usize, h: usize, tie: bool| {
        let (t, h) = (&page.heads[truth], head(h));
        let s = result.staves[h.staff].spacing_at(h.x);
        t.staff == h.staff && (t.x - h.x).abs() < 1.3 * s && (!tie || t.step == h.step)
    };
    let mut missed: Vec<&TruthCurve> = Vec::new();
    let whole: Vec<&TruthCurve> = page
        .curves
        .iter()
        .filter(|c| c.from.is_some() && c.to.is_some())
        .collect();
    for t in &whole {
        let tie = t.kind == TruthCurveKind::Tie;
        let same = |c: &Curve| {
            (c.kind == CurveKind::Tie) == tie
                && t.above.is_none_or(|a| a == c.above)
                && t.dashed == c.dashed
                && at(t.from.unwrap(), c.from, tie)
                && at(t.to.unwrap(), c.to, tie)
        };
        match found.iter().position(same) {
            Some(i) => drop(found.remove(i)),
            None => missed.push(t),
        }
    }
    println!(
        "{label:32} {} curves: {} missing, {} spurious",
        whole.len(),
        missed.len(),
        found.len()
    );
    // The same once more in the output, compared with the original score.
    let mut truth = score::curves(&page.musicxml);
    truth.retain(|c| c.to.0 < page.measures);
    let (lost, extra) = difference(&truth, &score::curves(&to_musicxml(result)));
    println!(
        "{label:32} output: {} of {} curves missing, {} extra",
        lost.len(),
        truth.len(),
        extra.len()
    );
    if std::env::var_os("OMR_VERBOSE").is_some() {
        lost.iter().for_each(|c| println!("   lost     {c:?}"));
        extra.iter().for_each(|c| println!("   extra    {c:?}"));

        for t in &missed {
            let (a, b) = (&page.heads[t.from.unwrap()], &page.heads[t.to.unwrap()]);
            println!(
                "   missing  {:?} above {:?} staff {} {:.0},{:.0} -> staff {} {:.0},{:.0}",
                t.kind, t.above, a.staff, a.x, a.y, b.staff, b.x, b.y
            );
        }
        for c in &found {
            let (a, b) = (head(c.from), head(c.to));
            println!(
                "   spurious {:?} above {} dashed {} staff {} {:.0},{:.0} -> staff {} {:.0},{:.0} score {:.2}",
                c.kind, c.above, c.dashed, a.staff, a.x, a.y, b.staff, b.x, b.y, c.score
            );
        }
    }
    (missed.len(), found.len())
}

/// Photos can show other staves, such as handwritten ones. Like a user, this deletes them.
fn without_other_staves(page: &Page, result: omr_core::Page) -> omr_core::Page {
    let mut by_hand = Corrections::default();
    let middle = |s: &Staff| ((s.x0 + s.x1) / 2.0, s.center_y((s.x0 + s.x1) / 2.0));
    let known = |s: &Staff| {
        let (x, y) = middle(s);
        page.staves.iter().any(|t| {
            let near = t.lines[2]
                .iter()
                .min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs()));
            near.is_some_and(|p| (p.0 - x).abs() < 3.5 * s.spacing_at(x) && (p.1 - y).abs() < 2.0 * s.spacing_at(x))
        })
    };
    let others = result.staves.iter().filter(|s| !known(s));
    by_hand.staves = others
        .map(|s| Change {
            at: Some(middle(s)),
            new: None,
        })
        .collect();
    if by_hand.staves.is_empty() {
        result
    } else {
        Recognizer::new(&page.image).run(&by_hand)
    }
}

fn evaluate(label: &str, page: &Page, result: omr_core::Page) -> Score {
    let result = without_other_staves(page, result);
    let signature_errors = signature_errors(label, page, &result);
    let score_missing = score_missing(label, page, &result);
    let curve_errors = curve_errors(label, page, &result);
    let arpeggio_errors = arpeggio_errors(label, page, &result);
    let hairpin_errors = hairpin_errors(label, page, &result, result.staves[0].spacing_at(0.0));
    let articulation_errors = articulation_errors(label, page, &result, result.staves[0].spacing_at(0.0));
    let staves = &result.staves;
    let mut found: Vec<NoteHead> = result.heads;
    let mut score = Score {
        truth: page.heads.len(),
        found: found.len(),
        signature_errors,
        score_missing,
        curve_errors,
        hairpin_errors,
        arpeggio_errors,
        articulation_errors,
        accidental_errors: accidental_errors(
            label,
            page,
            result.accidentals,
            staves[0].spacing_at(page.image.width() as f32 / 2.0),
        ),
        length: result.rhythm.length,
        wrong_measures: result.rhythm.measures.iter().filter(|m| m.fit == Fit::Wrong).count(),
        barline_errors: barline_errors(label, page, staves, result.barlines),
        dynamics_errors: dynamics_errors(
            label,
            page,
            result.dynamics,
            staves[0].spacing_at(page.image.width() as f32 / 2.0),
        ),
        rest_errors: rest_errors(
            label,
            page,
            result.rests,
            staves[0].spacing_at(page.image.width() as f32 / 2.0),
        ),
        ..Score::default()
    };
    let mut missed: Vec<&TruthHead> = Vec::new();
    let mut wrong_kind = Vec::new();
    let mut wrong_values = Vec::new();
    for t in &page.heads {
        let s = staves[t.staff].spacing_at(t.x);
        let hit = found
            .iter()
            .enumerate()
            .filter(|(_, h)| h.staff == t.staff && h.step == t.step && (h.x - t.x).abs() < 0.6 * s)
            .min_by(|(_, a), (_, b)| {
                // Two voices can share a head.
                let other = |h: &NoteHead| (h.value, h.dots) != (t.value, t.dots);
                let distance = |h: &NoteHead| (h.x - t.x).abs();
                other(a).cmp(&other(b)).then(distance(a).total_cmp(&distance(b)))
            })
            .map(|(i, _)| i);
        match hit {
            Some(i) => {
                let h = found.swap_remove(i);
                score.correct += 1;
                if same_kind(t.kind, h.kind[0].value) {
                    score.kind += 1;
                } else {
                    wrong_kind.push(*t);
                }
                if (h.value, h.dots, h.grace.map(truth_grace)) != (t.value, t.dots, t.grace) {
                    wrong_values.push((*t, h.value, h.dots));
                }
            }
            None => missed.push(t),
        }
    }
    println!(
        "{label:32} recall {:.3}  precision {:.3}  kind {:.3}   ({} missing, {} spurious, {} wrong kind, {} wrong value)",
        score.recall(),
        score.precision(),
        score.kinds(),
        missed.len(),
        found.len(),
        wrong_kind.len(),
        wrong_values.len(),
    );
    if std::env::var_os("OMR_VERBOSE").is_some() {
        missed.iter().for_each(|t| println!("   missing  {t:?}"));
        found.iter().for_each(|h| println!("   spurious {h:?}"));
        wrong_kind.iter().for_each(|t| println!("   kind     {t:?}"));
        wrong_values
            .iter()
            .for_each(|(t, v, d)| println!("   value    {t:?} found {v} with {d} dots"));
    }
    score.wrong_values = wrong_values.len();
    score
}

/// Known weak spots with their own limits.
struct Limits {
    recall: f32,
    values: f32,
    /// Shares of the curves and of the notes in the output that may be missing.
    curves: f32,
    score: f32,
    accidentals: usize,
    /// Notes without their arpeggio, the page has 99 with one.
    arpeggios: usize,
    /// Missing, spurious and misclassified barlines.
    barlines: usize,
}

fn limits(label: &str) -> Limits {
    let usual = Limits {
        recall: 0.98,
        values: 0.95,
        curves: 0.07,
        score: if label.ends_with("/clean") { 0.01 } else { 0.08 },
        accidentals: 4,
        arpeggios: 0,
        barlines: 0,
    };
    match label {
        // Double flags merge with the stem in the noisy scan.
        "rhythm/scan" => Limits { recall: 0.97, ..usual },
        // Still wrong: one barline through all three staves is taken for a final one in the noisy scan.
        "sonata/scan" => Limits { barlines: 3, ..usual },
        // Still missing: a dashed slur with only two dashes in one of its lines, and ties that run along a staff line.
        _ if label.starts_with("ornaments/") => Limits {
            curves: 0.11,
            arpeggios: 6,
            ..usual
        },
        _ => usual,
    }
}

fn check(name: &str) {
    let length = if ["lyrics", "trio", "graces", "fingers"].contains(&name) {
        576
    } else {
        768
    };
    let failures = parallel(CASES, |(case, _)| {
        let label = format!("{name}/{case}");
        let (page, result) = pages::read(name, case);
        let r = evaluate(&label, &page, omr_core::Page::clone(&result));
        let limits = limits(&label);
        let failed = r.recall() < limits.recall
            || r.precision() < 0.97
            || r.kinds() < 0.99
            || r.values() < limits.values
            || r.accidental_errors > limits.accidentals
            || r.rest_errors > 0
            || r.barline_errors > limits.barlines
            || r.dynamics_errors > 0
            || r.hairpin_errors > 0
            || r.arpeggio_errors.0 > limits.arpeggios
            || r.arpeggio_errors.1 > 0
            || r.articulation_errors.0 as f32 > 0.05 * page.articulations.len() as f32
            || r.articulation_errors.1 > 0
            || r.signature_errors > 0
            || r.curve_errors.0 as f32 > limits.curves * page.curves.len() as f32
            || r.curve_errors.1 > 2
            || r.score_missing > limits.score
            || !r.rhythm_ok(length);
        failed.then_some(label)
    });
    let failures: Vec<String> = failures.into_iter().flatten().collect();
    assert!(failures.is_empty(), "not accurate enough: {failures:?}");
}

#[test]
fn fingers() {
    check("fingers");
}

/// The fingerings of a score, each with the pitch of its note, in a fixed order.
fn fingered_notes(musicxml: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for note in musicxml.split("<note").skip(1) {
        let place =
            ["step", "octave", "staff"].map(|tag| note.split(&format!("<{tag}>")).nth(1).map_or("", |t| &t[..1]));
        for digit in note.split("<fingering").skip(1) {
            let digit = digit.split_once('>').map_or("", |t| &t.1[..1]);
            out.push(format!("{} {digit}", place.join(" ")));
        }
    }
    out.sort();
    out
}

#[test]
fn fingerings() {
    let truth = fingered_notes(&std::fs::read_to_string(omr_testkit::fixture_path("fingers", "musicxml")).unwrap());
    assert!(truth.len() > 100);
    let failures = parallel(CASES, |(case, _)| {
        let found = fingered_notes(&to_musicxml(&pages::read("fingers", case).1));
        let (missing, wrong) = (without(&truth, &found), without(&found, &truth));
        println!(
            "fingers/{case:12} {} fingerings: missing {missing:?}, wrong {wrong:?}",
            truth.len()
        );
        (missing.len() + wrong.len() > 0).then_some(case)
    });
    let failures: Vec<&str> = failures.into_iter().flatten().collect();
    assert!(failures.is_empty(), "fingerings missing or wrong: {failures:?}");
}

/// The items of a sorted list that another one does not have, as often as they are missing.
fn without(all: &[String], others: &[String]) -> Vec<String> {
    let mut others = others.to_vec();
    let mut out = all.to_vec();
    out.retain(|item| match others.iter().position(|o| o == item) {
        Some(i) => {
            others.swap_remove(i);
            false
        }
        None => true,
    });
    out
}

#[test]
fn melody() {
    check("melody");
}

#[test]
fn lyrics() {
    check("lyrics");
}

#[test]
fn chords() {
    check("chords");
}

#[test]
fn piano() {
    check("piano");
}

#[test]
fn ledger() {
    check("ledger");
}

#[test]
fn rhythm() {
    check("rhythm");
}

#[test]
fn trio() {
    check("trio");
}

/// The staff of the violin is much smaller than those of the piano.
#[test]
fn sonata() {
    check("sonata");
}

#[test]
fn slurs() {
    check("slurs");
}

#[test]
fn graces() {
    check("graces");
}

#[test]
fn marks() {
    check("marks");
}

/// Photos sent by messenger are small. Marks and accidentals are only a few pixels large there.
#[test]
fn marks_in_a_small_photo() {
    let (page, result) = pages::read("marks", "messenger");
    let r = evaluate("marks/messenger", &page, omr_core::Page::clone(&result));
    assert!(r.articulation_errors.0 as f32 <= 0.15 * page.articulations.len() as f32);
    assert_eq!(r.articulation_errors.1, 0, "spurious articulations");
    assert_eq!(r.accidental_errors, 0);
}

/// There, breath marks lose their tips, and the heads of grace notes look as large as others.
#[test]
fn breath_marks_and_grace_notes_in_a_small_photo() {
    parallel(vec!["melody", "graces"], |name| {
        let (page, result) = pages::read(name, "messenger");
        let r = evaluate(&format!("{name}/messenger"), &page, omr_core::Page::clone(&result));
        assert!(r.dynamics_errors <= 1, "{name}: breath marks");
        assert!(r.score_missing <= 0.12, "{name}: grace notes");
    });
}

/// Out of focus, stems and staff lines get so wide and pale that every value would be wrong.
#[test]
fn photos_out_of_focus() {
    parallel(vec!["rhythm", "trio", "marks"], |name| {
        let (page, result) = pages::read(name, "blur-2");
        let r = evaluate(&format!("{name}/blur-2"), &page, omr_core::Page::clone(&result));
        assert!(
            r.recall() == 1.0 && r.precision() == 1.0 && r.values() >= 0.99,
            "{name}: notes"
        );
        assert_eq!(r.barline_errors, 0, "{name}: barlines");
        assert!(r.accidental_errors <= 1, "{name}: accidentals");
        assert!(r.score_missing <= 0.02, "{name}: score");
    });
}

#[test]
fn ornaments() {
    check("ornaments");
}

#[test]
fn real_pages() {
    if pages::real().is_empty() {
        println!("testdata/private is missing, skipping real pages");
    }
    parallel(pages::real(), |real| {
        let (name, page) = (&real.name, &real.page);
        let r = evaluate(name, page, real.result().clone());
        // A whole note lasts 768.
        let length = 768 * page.signature.beats / page.signature.beat_type;
        assert!(
            r.recall() >= 0.99
                && r.precision() >= 0.99
                && r.kinds() >= 0.99
                && r.values() >= 0.99
                && r.accidental_errors == 0
                && r.rest_errors == 0
                && r.barline_errors == 0
                && r.dynamics_errors == 0
                && r.hairpin_errors == 0
                && r.arpeggio_errors == (0, 0)
                && r.articulation_errors == (0, 0)
                && r.signature_errors == 0
                && r.curve_errors == (0, 0)
                && r.score_missing == 0.0
                && r.rhythm_ok(length),
            "{name}: not accurate enough"
        );
    });
}

/// Only prints: `cargo test --test symbols -- --ignored --nocapture drafts`. With `OMR_CASES=clean,photo` also the
/// verified pages and these variants of the synthetic ones, also of [`HARDER`], to compare settings quickly.
#[test]
#[ignore]
fn drafts() {
    let mut pages = load_drafts();
    if let Ok(cases) = std::env::var("OMR_CASES") {
        pages.extend(load_real());
        for (case, distort) in CASES
            .iter()
            .chain(&HARDER)
            .filter(|c| cases.split(',').any(|name| name == c.0))
        {
            pages.extend(FIXTURES.map(|f| (format!("{f}/{case}"), distort(load(f)))));
        }
    }
    parallel(pages, |(name, page)| {
        let r = evaluate(&name, &page, recognize(&page.image));
        println!("{name}: output {:.1} % missing", 100.0 * r.score_missing);
    });
}

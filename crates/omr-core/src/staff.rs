//! Lokale Erkennung der Notensysteme (je fünf Linien).
//!
//! 1. Die Seite wird in schmale senkrechte Streifen geteilt. Pro Streifen werden Gruppen aus fünf
//!    gleich weit entfernten Linien gesucht ([`Comb`]), jeweils für mehrere mögliche Neigungen.
//! 2. Treffer benachbarter Streifen werden zu Spuren verbunden ([`Track`]).
//! 3. Jede Spur wird zu einem glatten Kurvenmodell ([`Model`]), das wiederholt an den Linienpixeln
//!    nachgemessen und nach links und rechts bis zum tatsächlichen Linienende verlängert wird.
//!
//! Koordinaten sind kontinuierlich: Pixel i deckt [i, i+1) ab, seine Mitte liegt bei i + 0,5.

use crate::binarize::BinaryImage;
use crate::runs::{ColumnRuns, Scale, estimate_scale};

pub const LINES: usize = 5;

/// Mindestzahl an Streifen mit Treffer, damit eine Spur als System infrage kommt.
const MIN_HITS: usize = 4;

/// Streckenzug mit aufsteigenden x-Werten.
#[derive(Clone, Debug, Default)]
pub struct Polyline {
    pub points: Vec<(f32, f32)>,
}

impl Polyline {
    /// Linear interpoliert, außerhalb linear fortgesetzt.
    pub fn y_at(&self, x: f32) -> f32 {
        let p = &self.points;
        match p.len() {
            0 => return f32::NAN,
            1 => return p[0].1,
            _ => {}
        }
        let i = p.partition_point(|q| q.0 <= x).clamp(1, p.len() - 1);
        let ((xa, ya), (xb, yb)) = (p[i - 1], p[i]);
        ya + (yb - ya) * (x - xa) / (xb - xa)
    }
}

/// Ein erkanntes Notensystem.
#[derive(Clone, Debug)]
pub struct Staff {
    /// Linien von oben nach unten.
    pub lines: [Polyline; LINES],
    /// Lokaler (senkrecht gemessener) Linienabstand s(x) als Stützstellen (x, s).
    pub spacing: Vec<(f32, f32)>,
    pub x0: f32,
    pub x1: f32,
    /// Geschätzte Liniendicke in Pixeln.
    pub thickness: f32,
    /// Anteil der Spalten × Linien, an denen tatsächlich Tinte liegt (0..1).
    pub confidence: f32,
}

impl Staff {
    /// Höhe der mittleren Linie.
    pub fn center_y(&self, x: f32) -> f32 {
        self.lines[LINES / 2].y_at(x)
    }

    pub fn spacing_at(&self, x: f32) -> f32 {
        (self.lines[LINES - 1].y_at(x) - self.lines[0].y_at(x)) / (LINES - 1) as f32
    }

    /// Steigung dy/dx, gemittelt über etwa einen Linienabstand.
    pub fn slope_at(&self, x: f32) -> f32 {
        let h = self.spacing_at(x).max(1.0);
        (self.center_y(x + h) - self.center_y(x - h)) / (2.0 * h)
    }

    /// Seitenhöhe zur Lage `t` in Linienabständen unter der Mittellinie (−2..2 = auf den Linien).
    pub fn y_at(&self, t: f32, x: f32) -> f32 {
        let pos = t + (LINES / 2) as f32;
        let k = pos.floor().clamp(0.0, (LINES - 2) as f32) as usize;
        if (0.0..=(LINES - 1) as f32).contains(&pos) {
            let (a, b) = (self.lines[k].y_at(x), self.lines[k + 1].y_at(x));
            a + (b - a) * (pos - k as f32)
        } else if pos < 0.0 {
            self.lines[0].y_at(x) + pos * self.spacing_at(x)
        } else {
            self.lines[LINES - 1].y_at(x) + (pos - (LINES - 1) as f32) * self.spacing_at(x)
        }
    }
}

/// Findet alle Notensysteme, sortiert von oben nach unten.
pub fn detect_staves(img: &BinaryImage) -> Vec<Staff> {
    let runs = ColumnRuns::new(img);
    let Some(scale) = estimate_scale(&runs) else {
        return Vec::new();
    };
    let detector = Detector::new(&runs, scale, img.height());
    let combs: Vec<Vec<Comb>> = (0..detector.strips()).map(|i| detector.find_combs(i)).collect();
    // Beste Spuren zuerst. Sie wachsen beim Verlängern über ihre Bruchstücke hinweg, die danach
    // ohne teure Vermessung entfallen.
    let mut tracks = track(&combs);
    let score = |t: &Track| t.iter().map(|(_, c)| c.score).sum::<f32>();
    let mut kept: Vec<Staff> = Vec::new();
    while let Some(best) = (0..tracks.len()).max_by(|&a, &b| score(&tracks[a]).total_cmp(&score(&tracks[b]))) {
        let t = tracks.swap_remove(best);
        if kept.iter().any(|k| detector.belongs_to(&t, k)) {
            continue;
        }
        let Some(staff) = detector.refine(&t) else {
            continue;
        };
        // Endet das System vor einer Lücke in der Spur, wird der Rest als eigenes System geprüft.
        let (left, rest): (Track, Track) = t.into_iter().partition(|(i, _)| detector.strip_center(*i) < staff.x0);
        let right: Track = rest.into_iter().filter(|(i, _)| detector.strip_center(*i) > staff.x1).collect();
        tracks.extend([left, right].into_iter().filter(|t| t.len() >= MIN_HITS));
        if !kept.iter().any(|k| collides(k, &staff)) {
            kept.push(staff);
        }
    }
    let mid = |s: &Staff| s.center_y((s.x0 + s.x1) / 2.0);
    kept.sort_by(|a, b| mid(a).total_cmp(&mid(b)));
    kept
}

/// Überlappen sich die beiden Systeme auf der Seite, oder liegen sie unplausibel dicht beieinander?
/// Letzteres passiert bei dichten Hilfslinien, die mit der äußersten Notenlinie ein falsches System bilden.
fn collides(a: &Staff, b: &Staff) -> bool {
    const MIN_DISTANCE: f32 = 5.5; // Mitte zu Mitte, in Linienabständen; 4 = gemeinsame Linie
    let (lo, hi) = (a.x0.max(b.x0), a.x1.min(b.x1));
    if lo >= hi {
        return false;
    }
    let x = (lo + hi) / 2.0;
    (a.center_y(x) - b.center_y(x)).abs() < MIN_DISTANCE * a.spacing_at(x).max(b.spacing_at(x))
}

/// Fünf gleichabständige Linien in einem Streifen.
#[derive(Clone, Copy, Debug)]
struct Comb {
    center: f32,
    spacing: f32,
    slope: f32,
    /// Summe der Linien-Abdeckungen (max. 5) minus Abzug für ungleiche Abstände.
    score: f32,
}

/// Verkettete Treffer: (Streifennummer, Treffer).
type Track = Vec<(usize, Comb)>;

struct Detector<'a> {
    runs: &'a ColumnRuns,
    scale: Scale,
    height: usize,
    strip_width: usize,
    /// Längere Läufe gehören zu Symbolen, nicht zu einer Notenlinie.
    max_line_run: u32,
}

impl<'a> Detector<'a> {
    fn new(runs: &'a ColumnRuns, scale: Scale, height: usize) -> Self {
        Self {
            runs,
            scale,
            height,
            strip_width: ((2.0 * scale.spacing).round() as usize).max(8),
            max_line_run: (1.8 * scale.thickness + 1.0).ceil() as u32,
        }
    }

    fn strips(&self) -> usize {
        self.runs.width() / self.strip_width
    }

    fn strip_center(&self, strip: usize) -> f32 {
        (strip as f32 + 0.5) * self.strip_width as f32
    }

    /// Liegt die Spur überwiegend auf einem bereits erkannten System?
    fn belongs_to(&self, track: &Track, staff: &Staff) -> bool {
        let inside = track
            .iter()
            .filter(|(i, c)| {
                let x = self.strip_center(*i);
                (staff.x0..=staff.x1).contains(&x) && (staff.center_y(x) - c.center).abs() < 4.0 * c.spacing
            })
            .count();
        2 * inside > track.len()
    }

    fn find_combs(&self, strip: usize) -> Vec<Comb> {
        const MAX_SLOPE: f32 = 0.2;
        // Innerhalb eines Streifens darf eine Linie höchstens um ihre halbe Dicke verschmieren.
        let step = (self.scale.thickness / self.strip_width as f32).clamp(0.02, 0.1);
        let n = (MAX_SLOPE / step).ceil() as i32;
        let mut all: Vec<Comb> = (-n..=n)
            .flat_map(|i| {
                let slope = i as f32 * step;
                self.combs_from_peaks(&self.line_peaks(strip, slope), slope)
            })
            .collect();
        // Bei Gleichstand die flachere Neigung bevorzugen.
        all.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.slope.abs().total_cmp(&b.slope.abs())));
        let mut best: Vec<Comb> = Vec::new();
        for c in all {
            if best.iter().all(|b| (b.center - c.center).abs() > 0.5 * c.spacing) {
                best.push(c);
            }
        }
        best
    }

    /// Projektionsprofil dünner Läufe entlang der Neigung `slope`; liefert (y, Abdeckung) der Spitzen.
    fn line_peaks(&self, strip: usize, slope: f32) -> Vec<(f32, f32)> {
        const MIN_COVERAGE: f32 = 0.3;
        let x0 = strip * self.strip_width;
        let xc = self.strip_center(strip);
        let mut hist = vec![0u32; self.height + 1];
        for x in x0..x0 + self.strip_width {
            let shift = slope * (x as f32 + 0.5 - xc);
            for run in self.runs.column(x).iter().filter(|r| r.len <= self.max_line_run) {
                let y = run.center() - shift;
                if y >= 0.0 && y < hist.len() as f32 {
                    hist[y as usize] += 1;
                }
            }
        }
        let r = (self.scale.thickness / 2.0).round().max(1.0) as usize;
        let window = |y: usize| y.saturating_sub(r)..(y + r + 1).min(hist.len());
        let smooth: Vec<u32> = (0..hist.len()).map(|y| hist[window(y)].iter().sum()).collect();
        let reach = ((0.25 * self.scale.spacing) as usize).max(2);
        let min = MIN_COVERAGE * self.strip_width as f32;
        let mut peaks = Vec::new();
        for y in 0..smooth.len() {
            let v = smooth[y];
            if (v as f32) < min {
                continue;
            }
            let before = &smooth[y.saturating_sub(reach)..y];
            let after = &smooth[y + 1..(y + reach + 1).min(smooth.len())];
            if before.iter().any(|&b| b >= v) || after.iter().any(|&a| a > v) {
                continue;
            }
            // Bins sind auf ganze Pixel abgerundet, daher + 0,5.
            let mean = window(y).map(|i| (i as f32 + 0.5) * hist[i] as f32).sum::<f32>() / v as f32;
            peaks.push((mean, (v as f32 / self.strip_width as f32).min(1.0)));
        }
        peaks
    }

    fn combs_from_peaks(&self, peaks: &[(f32, f32)], slope: f32) -> Vec<Comb> {
        // Der lokale Abstand darf deutlich vom Seitenmittel abweichen (Perspektive, kleine Systeme).
        let (min_s, max_s) = (0.6 * self.scale.spacing, 1.6 * self.scale.spacing);
        const MIN_SCORE: f32 = 2.5;
        let mut combs = Vec::new();
        for (i, top) in peaks.iter().enumerate() {
            for bottom in &peaks[i + 1..] {
                let s = (bottom.0 - top.0) / (LINES - 1) as f32;
                if s < min_s {
                    continue;
                }
                if s > max_s {
                    break;
                }
                let tol = (0.12 * s).max(1.0);
                let (mut score, mut missing, mut error) = (top.1 + bottom.1, 0, 0.0);
                for k in 1..LINES - 1 {
                    let want = top.0 + k as f32 * s;
                    let from = peaks.partition_point(|p| p.0 < want - tol);
                    let hit = peaks[from..]
                        .iter()
                        .take_while(|p| p.0 <= want + tol)
                        .min_by(|a, b| (a.0 - want).abs().total_cmp(&(b.0 - want).abs()));
                    match hit {
                        Some(p) => {
                            score += p.1;
                            error += (p.0 - want).abs() / s;
                        }
                        None => missing += 1,
                    }
                }
                score -= error;
                if missing <= 1 && score >= MIN_SCORE {
                    combs.push(Comb { center: (top.0 + bottom.0) / 2.0, spacing: s, slope, score });
                }
            }
        }
        combs
    }

    /// Macht aus einer Spur ein vermessenes Notensystem oder verwirft sie.
    fn refine(&self, track: &Track) -> Option<Staff> {
        const MIN_LENGTH: f32 = 8.0; // in Linienabständen
        const MIN_CONFIDENCE: f32 = 0.8;
        let mut model = Model::from_track(track, |i| self.strip_center(i));
        model = self.fit(&model);
        // Von der sichersten Stelle nach außen messen: Die Spur kann echte Lücken übersprungen haben.
        let anchor = track.iter().max_by(|a, b| a.1.score.total_cmp(&b.1.score))?.0;
        let anchor = self.strip_center(anchor);
        let mut x0 = self.walk(&model, anchor, model.x[0], -1.0);
        let mut x1 = self.walk(&model, anchor, *model.x.last()?, 1.0);
        // Schrittweise verlängern: nach jedem Stück neu messen, damit sich kein Fehler aufschaukelt.
        let mut shifts = 0;
        for _ in 0..200 {
            // Etwas weiter innen beginnen, damit zu lang geratene Enden auch gekürzt werden.
            let left = self.walk(&model, x0 + 2.0 * model.at(x0).1, x0, -1.0);
            let right = self.walk(&model, x1 - 2.0 * model.at(x1).1, x1, 1.0);
            let done = (left - x0).abs() < 0.5 && (right - x1).abs() < 0.5;
            (x0, x1) = (left, right);
            if x1 - x0 < MIN_LENGTH * model.at(x0).1 {
                return None;
            }
            model = self.fit(&model.resample(x0, x1, self.strip_width as f32));
            if done {
                let shift = self.line_shift(&model, x0, x1);
                if shift == 0.0 || shifts == LINES {
                    break;
                }
                shifts += 1;
                for (c, s) in model.center.iter_mut().zip(&model.spacing) {
                    *c += shift * s;
                }
                model = self.fit(&model);
            }
        }
        let staff = model.into_staff(x0, x1, self.scale.thickness);
        let confidence = self.coverage(&staff);
        (confidence >= MIN_CONFIDENCE).then_some(Staff { confidence, ..staff })
    }

    /// Dichte Hilfslinien können eine Notenlinie vortäuschen, das System liegt dann um eine Linie zu hoch
    /// oder zu tief. Echte Linien laufen aber durch: Ist die nächste Linie jenseits des einen Randes
    /// besser belegt als die äußerste am anderen, muss das Modell um einen Abstand verschoben werden.
    fn line_shift(&self, model: &Model, x0: f32, x1: f32) -> f32 {
        const MARGIN: f32 = 0.05;
        let coverage = |line: f32| {
            let columns = x0.max(0.0) as usize..(x1 as usize).min(self.runs.width());
            let n = columns.len().max(1);
            let hits = columns.filter(|&col| {
                let x = col as f32 + 0.5;
                let (c, s) = model.at(x);
                self.ink_near(col, c + (line - 2.0) * s, self.ink_tolerance(s))
            });
            hits.count() as f32 / n as f32
        };
        let last = (LINES - 1) as f32;
        if coverage(-1.0) > coverage(last) + MARGIN {
            -1.0
        } else if coverage(last + 1.0) > coverage(0.0) + MARGIN {
            1.0
        } else {
            0.0
        }
    }

    /// Liegt in Spalte `x` nahe der Höhe `y` Tinte (egal ob Linie oder Symbol)?
    fn ink_near(&self, x: usize, y: f32, tol: f32) -> bool {
        let runs = self.runs.column(x);
        let below = runs.partition_point(|r| ((r.start + r.len) as f32) < y - tol);
        runs.get(below).is_some_and(|r| r.start as f32 <= y + tol)
    }

    /// Reicht ein einziger schwarzer Lauf von `top` bis `bottom`?
    fn is_solid(&self, x: f32, top: f32, bottom: f32) -> bool {
        let runs = self.runs.column(x as usize);
        let below = runs.partition_point(|r| ((r.start + r.len) as f32) < bottom - 1.0);
        runs.get(below).is_some_and(|r| r.start as f32 <= top + 1.0)
    }

    fn ink_tolerance(&self, spacing: f32) -> f32 {
        (0.1 * spacing).max(1.0)
    }

    fn lines_hit(&self, x: f32, y: impl Fn(usize) -> f32, spacing: f32) -> usize {
        let tol = self.ink_tolerance(spacing);
        (0..LINES).filter(|&k| self.ink_near(x as usize, y(k), tol)).count()
    }

    /// Läuft von `from` nach außen, solange die Linien weitergehen, höchstens etwas über das bisherige
    /// Ende `known` hinaus, und gibt das neue Ende zurück.
    fn walk(&self, model: &Model, from: f32, known: f32, dir: f32) -> f32 {
        const MAX_GAP: f32 = 1.0; // in Linienabständen
        const MAX_STEP: f32 = 4.0;
        const MAX_BLANK: f32 = 0.15;
        const MAX_SOLID: f32 = 1.0;
        let s = model.at(from).1;
        let mut x = from.clamp(0.5, self.runs.width() as f32 - 0.5);
        let mut end = x;
        let (mut blank, mut solid) = (0.0, 0.0);
        while (0.0..self.runs.width() as f32).contains(&x)
            && (x - end).abs() <= MAX_GAP * s
            && (x - known) * dir <= MAX_STEP * s
        {
            let hits = self.lines_hit(x, |k| model.line(k, x), s);
            // Durchgehend schwarz ist höchstens ein dicker Schlusstaktstrich, sonst der Tisch neben dem Blatt.
            solid = if self.is_solid(x, model.line(0, x), model.line(LINES - 1, x)) { solid + 1.0 } else { 0.0 };
            if solid > MAX_SOLID * s {
                end = x - dir * solid;
                break;
            }
            if hits >= LINES - 1 {
                end = x;
            }
            // Druckfehler unterbrechen einzelne Linien. Fehlen fast alle zugleich, ist das System zu
            // Ende, auch wenn dahinter eine Klammer steht, die alle fünf Höhen berührt.
            blank = if hits <= 1 { blank + 1.0 } else { 0.0 };
            if blank > (MAX_BLANK * s).max(1.0) {
                break;
            }
            x += dir;
        }
        // Von der Spaltenmitte zur Außenkante.
        end + dir * 0.5
    }

    fn coverage(&self, staff: &Staff) -> f32 {
        let columns = (staff.x0.max(0.0) as usize..(staff.x1 as usize).min(self.runs.width())).map(|x| x as f32 + 0.5);
        let n = columns.len().max(1);
        let hits: usize = columns
            .map(|x| self.lines_hit(x, |k| staff.lines[k].y_at(x), staff.spacing_at(x)))
            .sum();
        hits as f32 / (n * LINES) as f32
    }

    /// Misst die Linien rund um das Modell nach und glättet das Ergebnis.
    fn fit(&self, model: &Model) -> Model {
        const REACH: f32 = 5.0; // Glättungsfenster in Stützstellen
        let step = self.strip_width as f32;
        let mut center = Vec::new();
        let mut spacing = Vec::new();
        let mut measured = Vec::new();
        for (i, &x) in model.x.iter().enumerate() {
            let lines = self.measure(model, x);
            // Ausgleichsgerade über die gefundenen Linien: y = c + (k − 2) · s
            let pts: Vec<(f32, f32, f32)> = (0..LINES)
                .filter_map(|k| lines[k].map(|(y, w)| (k as f32 - 2.0, y, w)))
                .collect();
            let w: f32 = pts.iter().map(|p| p.2).sum();
            if pts.len() >= 3 {
                if let Some([c, s, _]) = weighted_poly(&pts, 1) {
                    center.push((x, c, w));
                    spacing.push((x, s, w));
                }
            }
            measured.push((i, lines));
        }
        if center.len() < 3 {
            return model.clone();
        }
        let c: Vec<f32> = model.x.iter().map(|&x| local_regression(&center, x, REACH * step, 2)).collect();
        let s: Vec<f32> = model.x.iter().map(|&x| local_regression(&spacing, x, 2.0 * REACH * step, 1)).collect();
        // Verbleibende systematische Abweichung einzelner Linien vom Gleichabstand (z. B. Perspektive).
        let deviation = std::array::from_fn(|k| {
            let pts: Vec<(f32, f32, f32)> = measured
                .iter()
                .filter_map(|(i, l)| l[k].map(|(y, w)| (model.x[*i], y - (c[*i] + (k as f32 - 2.0) * s[*i]), w)))
                .collect();
            (0..model.x.len())
                .map(|i| match pts.len() {
                    0..3 => 0.0,
                    _ => local_regression(&pts, model.x[i], 2.0 * REACH * step, 0).clamp(-0.15 * s[i], 0.15 * s[i]),
                })
                .collect()
        });
        Model { x: model.x.clone(), center: c, spacing: s, deviation }
    }

    /// Median-Lage jeder Linie rund um `x` mit Gewicht (Anteil belegter Spalten).
    fn measure(&self, model: &Model, x: f32) -> [Option<(f32, f32)>; LINES] {
        const MIN_COVERAGE: f32 = 0.25;
        let half = self.strip_width as f32 / 2.0;
        let from = (x - half).max(0.0) as usize;
        let to = ((x + half) as usize).min(self.runs.width());
        let mut residuals: [Vec<f32>; LINES] = Default::default();
        for col in from..to {
            let xc = col as f32 + 0.5;
            let runs = self.runs.column(col);
            let s = model.at(xc).1;
            for (k, res) in residuals.iter_mut().enumerate() {
                let want = model.line(k, xc);
                let reach = 0.3 * s;
                let first = runs.partition_point(|r| r.center() <= want - reach);
                let nearest = runs[first..]
                    .iter()
                    .take_while(|r| r.center() < want + reach)
                    .filter(|r| r.len <= self.max_line_run)
                    .map(|r| r.center() - want)
                    .min_by(|a, b| a.abs().total_cmp(&b.abs()));
                res.extend(nearest);
            }
        }
        std::array::from_fn(|k| {
            let res = &mut residuals[k];
            let coverage = res.len() as f32 / (to.saturating_sub(from)).max(1) as f32;
            (coverage >= MIN_COVERAGE).then(|| {
                res.sort_by(f32::total_cmp);
                // Getrimmtes Mittel: robust wie der Median, aber mit Subpixel-Auflösung.
                let cut = res.len() / 4;
                let core = &res[cut..res.len() - cut];
                (model.line(k, x) + core.iter().sum::<f32>() / core.len() as f32, coverage)
            })
        })
    }
}

/// Verbindet Treffer benachbarter Streifen über stetige Lage und stetigen Linienabstand.
fn track(combs: &[Vec<Comb>]) -> Vec<Track> {
    const MAX_GAP: usize = 5;
    const STRIP: f32 = 2.0; // Streifenbreite in Linienabständen
    let mut active: Vec<Track> = Vec::new();
    let mut done: Vec<Track> = Vec::new();
    for (strip, found) in combs.iter().enumerate() {
        let mut pairs = Vec::new();
        for (ti, t) in active.iter().enumerate() {
            let (last_strip, last) = *t.last().unwrap();
            let gap = (strip - last_strip) as f32;
            // Steigung aus den letzten Treffern, anfangs aus der Neigung des Treffers selbst.
            let (ref_strip, r) = t[t.len().saturating_sub(5)];
            let per_strip = if strip > ref_strip + 3 && last_strip > ref_strip {
                (last.center - r.center) / (last_strip - ref_strip) as f32
            } else {
                last.slope * STRIP * last.spacing
            };
            for (ci, c) in found.iter().enumerate() {
                let dy = (last.center + per_strip * gap - c.center).abs() / last.spacing;
                let ds = (c.spacing / last.spacing).ln().abs();
                if dy < 0.35 + 0.05 * gap && ds < 0.12 {
                    pairs.push((dy + 2.0 * ds - 0.05 * c.score, ti, ci));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut track_used = vec![false; active.len()];
        let mut comb_used = vec![false; found.len()];
        for (_, ti, ci) in pairs {
            if !track_used[ti] && !comb_used[ci] {
                (track_used[ti], comb_used[ci]) = (true, true);
                active[ti].push((strip, found[ci]));
            }
        }
        for (c, used) in found.iter().zip(comb_used) {
            if !used {
                active.push(vec![(strip, *c)]);
            }
        }
        let (keep, finished): (Vec<_>, Vec<_>) =
            active.into_iter().partition(|t| strip - t.last().unwrap().0 < MAX_GAP);
        active = keep;
        done.extend(finished);
    }
    done.extend(active);
    done.retain(|t| t.len() >= MIN_HITS);
    done
}

/// Kurvenmodell eines Systems an gleichmäßig verteilten Stützstellen.
#[derive(Clone)]
struct Model {
    x: Vec<f32>,
    center: Vec<f32>,
    spacing: Vec<f32>,
    deviation: [Vec<f32>; LINES],
}

impl Model {
    fn from_track(track: &Track, strip_center: impl Fn(usize) -> f32) -> Self {
        let pick = |f: fn(&Comb) -> f32| Polyline {
            points: track.iter().map(|(i, c)| (strip_center(*i), f(c))).collect(),
        };
        let (center, spacing) = (pick(|c| c.center), pick(|c| c.spacing));
        let x: Vec<f32> = (track[0].0..=track[track.len() - 1].0).map(strip_center).collect();
        Self {
            center: x.iter().map(|&x| center.y_at(x)).collect(),
            spacing: x.iter().map(|&x| spacing.y_at(x)).collect(),
            deviation: std::array::from_fn(|_| vec![0.0; x.len()]),
            x,
        }
    }

    /// Index und Anteil für lineare Interpolation bzw. Fortsetzung.
    fn locate(&self, x: f32) -> (usize, f32) {
        let i = self.x.partition_point(|&q| q <= x).clamp(1, self.x.len() - 1);
        (i - 1, (x - self.x[i - 1]) / (self.x[i] - self.x[i - 1]))
    }

    /// (Mitte, Linienabstand) bei `x`. Der Abstand wird außerhalb konstant gehalten.
    fn at(&self, x: f32) -> (f32, f32) {
        let (i, f) = self.locate(x);
        let g = f.clamp(0.0, 1.0);
        (
            self.center[i] + (self.center[i + 1] - self.center[i]) * f,
            self.spacing[i] + (self.spacing[i + 1] - self.spacing[i]) * g,
        )
    }

    fn deviation_at(&self, k: usize, x: f32) -> f32 {
        let (i, f) = self.locate(x);
        let d = &self.deviation[k];
        d[i] + (d[i + 1] - d[i]) * f.clamp(0.0, 1.0)
    }

    fn line(&self, k: usize, x: f32) -> f32 {
        let (c, s) = self.at(x);
        c + (k as f32 - 2.0) * s + self.deviation_at(k, x)
    }

    fn resample(&self, x0: f32, x1: f32, step: f32) -> Self {
        let n = ((x1 - x0) / step).ceil().max(2.0) as usize;
        let x: Vec<f32> = (0..=n).map(|i| x0 + (x1 - x0) * i as f32 / n as f32).collect();
        Self {
            center: x.iter().map(|&x| self.at(x).0).collect(),
            spacing: x.iter().map(|&x| self.at(x).1).collect(),
            deviation: std::array::from_fn(|k| x.iter().map(|&x| self.deviation_at(k, x)).collect()),
            x,
        }
    }

    fn into_staff(self, x0: f32, x1: f32, thickness: f32) -> Staff {
        Staff {
            lines: std::array::from_fn(|k| Polyline {
                points: self.x.iter().map(|&x| (x, self.line(k, x))).collect(),
            }),
            spacing: self.x.iter().copied().zip(self.spacing.iter().copied()).collect(),
            x0,
            x1,
            thickness,
            confidence: 0.0,
        }
    }
}

/// Lokale Polynomregression an der Stelle `x`; Ausreißer werden schrittweise abgewertet.
/// Punkte sind (x, y, Gewicht). Reicht das Fenster nicht aus, wird es vergrößert.
fn local_regression(points: &[(f32, f32, f32)], x: f32, reach: f32, degree: usize) -> f32 {
    let mut reach = reach;
    let mut near: Vec<(f32, f32, f32)>;
    loop {
        near = points
            .iter()
            .filter_map(|&(px, py, w)| {
                let u = (px - x) / reach;
                (u.abs() < 1.0).then(|| (u, py, w * (1.0 - u.abs().powi(3)).powi(3)))
            })
            .collect();
        if near.len() > degree + 2 || near.len() == points.len() {
            break;
        }
        reach *= 1.5;
    }
    let degree = degree.min(near.len().saturating_sub(1));
    let Some(first) = weighted_poly(&near, degree) else {
        return near.first().map_or(0.0, |p| p.1);
    };
    let mut fit = first;
    for _ in 0..3 {
        let residual = |p: &(f32, f32, f32)| (p.1 - (fit[0] + fit[1] * p.0 + fit[2] * p.0 * p.0)).abs();
        let mut abs: Vec<f32> = near.iter().map(residual).collect();
        abs.sort_by(f32::total_cmp);
        let limit = (6.0 * abs[abs.len() / 2]).max(0.2);
        let weighted: Vec<_> = near
            .iter()
            .map(|p| {
                let r = (residual(p) / limit).min(1.0);
                (p.0, p.1, p.2 * (1.0 - r * r).powi(2))
            })
            .collect();
        match weighted_poly(&weighted, degree) {
            Some(better) => fit = better,
            None => break,
        }
    }
    fit[0]
}

/// Gewichtete kleinste Quadrate für ein Polynom bis Grad 2; `None`, wenn das System singulär ist.
fn weighted_poly(points: &[(f32, f32, f32)], degree: usize) -> Option<[f32; 3]> {
    let n = degree + 1;
    let mut a = [[0.0f64; 4]; 3];
    for &(x, y, w) in points {
        let p = [1.0, x as f64, (x * x) as f64];
        for i in 0..n {
            for j in 0..n {
                a[i][j] += w as f64 * p[i] * p[j];
            }
            a[i][3] += w as f64 * p[i] * y as f64;
        }
    }
    for i in 0..n {
        let pivot = (i..n).max_by(|&r, &s| a[r][i].abs().total_cmp(&a[s][i].abs()))?;
        a.swap(i, pivot);
        if a[i][i].abs() < 1e-9 {
            return None;
        }
        for r in 0..n {
            if r != i {
                let f = a[r][i] / a[i][i];
                for c in 0..4 {
                    a[r][c] -= f * a[i][c];
                }
            }
        }
    }
    let mut out = [0.0; 3];
    for i in 0..n {
        out[i] = (a[i][3] / a[i][i]) as f32;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_regression_ignores_outlier() {
        let mut pts: Vec<_> = (0..20).map(|i| (i as f32, 3.0 + 0.5 * i as f32, 1.0)).collect();
        pts[10].1 += 8.0;
        assert!((local_regression(&pts, 10.0, 6.0, 2) - 8.0).abs() < 0.05);
    }

    #[test]
    fn empty_and_random_pages_have_no_staves() {
        assert!(detect_staves(&BinaryImage::from_fn(400, 400, |_, _| false)).is_empty());
        let mut seed = 1u32;
        let noise = BinaryImage::from_fn(600, 600, |_, _| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed >> 30 == 0
        });
        assert!(detect_staves(&noise).is_empty());
    }

    #[test]
    fn four_lines_are_not_a_staff() {
        let img = BinaryImage::from_fn(500, 200, |_, y| (50..98).contains(&y) && (y - 50) % 12 < 2);
        assert!(detect_staves(&img).is_empty());
    }
}

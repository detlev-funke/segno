//! Marks for the right pedal of a piano: "Ped." and the star where it is released. They are kept with the dynamics.

use crate::dynamics::Dynamic;
use crate::glyphs;
use crate::margin::{Blob, Margin, Picture};
use crate::symbols::CleanStaff;

/// [`Dynamic::mark`] where the pedal is pressed, and where it is released.
pub const PEDAL: &str = "Ped.";
pub const RELEASE: &str = "*";

pub(crate) fn is_pedal(mark: &str) -> bool {
    mark == PEDAL || mark == RELEASE
}

/// Height of the marks in staff spacings
const HEIGHT: std::ops::Range<f32> = 1.2..4.6;
const MIN_LIKENESS: f32 = 0.6;

/// A mark on the paper beside a staff
struct Found<'a> {
    margin: &'a Margin,
    /// It belongs to the staff above it.
    staff: usize,
    mark: &'static str,
    place: Blob,
    look: Picture,
    score: f32,
}

impl Found<'_> {
    fn on_page(&self, views: &[CleanStaff]) -> Dynamic {
        let (m, b) = (self.margin, &self.place);
        let (x0, y0) = m.to_page(views, b.x0 as f32, b.y0 as f32);
        let (x1, y1) = m.to_page(views, b.x1 as f32, b.y1 as f32);
        Dynamic {
            mark: self.mark.into(),
            staff: self.staff,
            x: (x0 + x1) / 2.0,
            y: (y0 + y1) / 2.0,
            half_width: (x1 - x0) / 2.0,
            half_height: (y1 - y0) / 2.0,
            score: self.score,
        }
    }
}

/// `margins`: the paper beside the staves, with the staff above it
pub(crate) fn detect_pedals(margins: &[(&Margin, usize)], views: &[CleanStaff]) -> Vec<Dynamic> {
    let signs = [
        (PEDAL, Picture::of_rows(&glyphs::PEDAL)),
        (PEDAL, Picture::of_rows(&glyphs::OLD_PEDAL)),
        (RELEASE, Picture::of_rows(&glyphs::RELEASE)),
    ];
    let mut found: Vec<Found> = Vec::new();
    for &(m, staff) in margins {
        for place in groups(m) {
            let look = m.picture(&place);
            let like = signs
                .iter()
                .filter(|(_, p)| (0.75..1.35).contains(&(look.ratio / p.ratio)));
            let like = like.map(|(mark, p)| (*mark, look.likeness(p)));
            let Some((mark, score)) = like.max_by(|a, b| a.1.total_cmp(&b.1)) else {
                continue;
            };
            if score >= MIN_LIKENESS {
                found.push(Found {
                    margin: m,
                    staff,
                    mark,
                    place,
                    look,
                    score,
                });
            }
        }
    }
    let mut out = Vec::new();
    add(&mut out, &found, views);
    let more: Vec<Found> = [PEDAL, RELEASE]
        .iter()
        .flat_map(|mark| touching(margins, views, found.iter().filter(|f| f.mark == *mark)))
        .collect();
    add(&mut out, &more, views);
    out
}

/// Keeps the best ones of those at the same place.
fn add(out: &mut Vec<Dynamic>, found: &[Found], views: &[CleanStaff]) {
    let mut all: Vec<Dynamic> = found.iter().map(|f| f.on_page(views)).collect();
    all.sort_by(|a, b| b.score.total_cmp(&a.score));
    for d in all {
        if !out.iter().any(|o| o.contains(d.x, d.y) || d.contains(o.x, o.y)) {
            out.push(d);
        }
    }
}

/// Marks that touch notes or other signs look the same as the best one of their page, `known`.
fn touching<'a>(
    margins: &[(&'a Margin, usize)],
    views: &[CleanStaff],
    known: impl Iterator<Item = &'a Found<'a>>,
) -> Vec<Found<'a>> {
    const MIN_SAME: f32 = 0.65;
    /// It is searched on smaller paper first, where some of the likeness is lost.
    const SMALLER: usize = 4;
    const MIN_THERE: f32 = 0.4;
    /// Ink compared with the best one. Other signs add some.
    const INK: std::ops::Range<f32> = 0.7..2.0;
    let Some(best) = known.max_by(|a, b| a.score.total_cmp(&b.score)) else {
        return Vec::new();
    };
    let size = best.on_page(views);
    let usual = best.margin.mean(&best.place);
    let mut out = Vec::new();
    for &(m, staff) in margins {
        let zoom = m.spacing / views[m.staff].staff.spacing_at(size.x);
        let (w, h) = (2.0 * size.half_width * zoom, 2.0 * size.half_height * zoom);
        let window = |x: usize, y: usize, k: usize| Blob {
            x0: x,
            x1: x + (w / k as f32).round() as usize,
            y0: y,
            y1: y + (h / k as f32).round() as usize,
        };
        let small = m.reduced(SMALLER);
        let all = window(0, 0, SMALLER);
        let rows = 0..small.height.saturating_sub(all.y1);
        for (x, y) in rows.flat_map(|y| (0..small.width.saturating_sub(all.x1)).map(move |x| (x, y))) {
            let place = window(x, y, SMALLER);
            let there = INK.contains(&(small.mean(&place) / usual));
            if !there || small.picture(&place).likeness(&best.look) < MIN_THERE {
                continue;
            }
            let near = |i: usize| (i * SMALLER).saturating_sub(SMALLER / 2)..=i * SMALLER + SMALLER / 2;
            let places = near(y).flat_map(|v| near(x).map(move |u| window(u, v, 1)));
            let looks = places.map(|place| {
                let look = m.picture(&place);
                (look.likeness(&best.look), place, look)
            });
            let closest = looks.max_by(|a, b| a.0.total_cmp(&b.0));
            out.extend(closest.filter(|c| c.0 >= MIN_SAME).map(|(score, place, look)| Found {
                margin: m,
                staff,
                mark: best.mark,
                place,
                look,
                score,
            }));
        }
    }
    out
}

/// Pieces of ink next to each other that are as high as a mark together: its letters can be connected or in pieces.
fn groups(m: &Margin) -> Vec<Blob> {
    const GAP: f32 = 0.5;
    const MAX_PIECES: usize = 9;
    let s = m.spacing;
    let mut blobs = m.blobs();
    blobs.retain(|b| b.height() < HEIGHT.end * s && b.width() < 1.5 * HEIGHT.end * s);
    let mut out = Vec::new();
    for (i, first) in blobs.iter().enumerate() {
        let mut all = *first;
        for (k, next) in std::iter::once(first).chain(&blobs[i + 1..]).enumerate() {
            let level = next.y0 < all.y1 + (0.3 * s) as usize && all.y0 < next.y1 + (0.3 * s) as usize;
            if next.x0 as f32 > all.x1 as f32 + GAP * s || k > 4 * MAX_PIECES {
                break;
            }
            if !level {
                continue;
            }
            all = all.with(*next);
            if all.height() >= HEIGHT.end * s {
                break;
            }
            if all.height() >= HEIGHT.start * s {
                out.push(all);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::Drawing;
    use crate::recognize::Page;
    use crate::{recognize, to_musicxml};

    const PLACES: [(&str, f32); 4] = [(PEDAL, 440.0), (RELEASE, 610.0), (PEDAL, 840.0), (RELEASE, 1130.0)];

    /// Four quarters with two pairs of marks below the staff, the second one of which touches other ink, if `touching`
    fn read(pedal: &[&str], touching: bool) -> Page {
        const Y: f32 = 420.0;
        let mut page = Drawing::staff();
        for x in [400.0, 600.0, 800.0, 1000.0] {
            page.head(x, 1, 1.0);
            page.stem(x, 1, 1.0, page.y(8));
        }
        page.line((1200.0, page.y(4)), (1200.0, page.y(-4)), 4.0);
        for (mark, x) in PLACES {
            page.letter(if mark == PEDAL { pedal } else { &glyphs::RELEASE }, (x, Y));
        }
        if touching {
            page.blot(825.0, Y - 1.15 * crate::drawing::SPACING);
            page.line((1140.0, Y - 60.0), (1140.0, Y - 10.0), 4.0);
        }
        recognize(page.image())
    }

    #[test]
    fn marks_below_the_staff() {
        for (pedal, touching) in [&glyphs::PEDAL[..], &glyphs::OLD_PEDAL]
            .iter()
            .flat_map(|p| [(p, false), (p, true)])
        {
            let page = read(pedal, touching);
            let marks: Vec<(&str, f32)> = page.dynamics.iter().map(|d| (d.mark.as_str(), d.x)).collect();
            assert_eq!(marks.len(), PLACES.len(), "{touching} {marks:?}");
            for (found, place) in marks.iter().zip(PLACES) {
                assert!(
                    found.0 == place.0 && (found.1 - place.1).abs() < 8.0,
                    "{touching} {marks:?}"
                );
            }
        }
    }

    #[test]
    fn marks_in_musicxml() {
        let xml = to_musicxml(&read(&glyphs::PEDAL, false));
        let places: Vec<usize> = ["start", "stop"]
            .iter()
            .flat_map(|t| {
                xml.match_indices(&format!("<pedal type=\"{t}\" "))
                    .map(|m| m.0)
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(places.len(), 4, "{xml}");
        assert!(places[0] < places[2] && places[2] < places[1] && places[1] < places[3]);
    }
}

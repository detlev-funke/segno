//! The lines behind the last syllable of a word that show how long it is held. They stand on the baseline of the lyrics and
//! end below the last note of the syllable.

use crate::heads::NoteHead;
use crate::lyrics::Syllable;
use crate::staff::Staff;
use image::GrayImage;

/// Largest gap between a word and its line, in x-heights
const GAP: f32 = 1.6;
/// Smallest length of a line. Those of short notes are hardly longer than a hyphen.
const LENGTH: f32 = 0.7;
/// Columns without a line that can lie within it, where a stem or a speck covers it
const SKIP: f32 = 0.35;

/// Searches the lines behind all syllables, which are sorted by staff, verse and place.
pub(crate) fn find_extenders(level: &GrayImage, syllables: &mut [Syllable], staves: &[Staff], heads: &[NoteHead]) {
    for i in 0..syllables.len() {
        let (own, next) = (&syllables[i], syllables.get(i + 1));
        let next = next.filter(|n| (n.staff, n.verse) == (own.staff, own.verse));
        let end = next.map_or(level.width() as f32, |n| n.x - n.half_width);
        let staff = &staves[own.staff];
        let found = match own.held {
            Some(false) => None,
            _ if own.hyphen => None,
            held => {
                let printed = (!own.added).then(|| printed(level, own, staff.slope_at(own.x), end));
                let last = || {
                    let mut notes = vec![heads[own.head.filter(|_| held.is_some())?].x];
                    notes.extend(heads.iter().filter(|h| h.staff == own.staff).map(|h| h.x));
                    let next = next.map_or(f32::MAX, |n| n.head.map_or(n.x, |h| heads[h].x));
                    until_last_note(own, staff, &notes, next)
                };
                printed.flatten().or_else(last)
            }
        };
        syllables[i].extender = found;
    }
}

/// The line that was set by hand and is not in the image: from the word to its last note. `notes`: places of its first note and
/// of all that can follow, `next`: that of the next syllable
fn until_last_note(own: &Syllable, staff: &Staff, notes: &[f32], next: f32) -> Option<[f32; 4]> {
    let s = staff.spacing_at(own.x);
    let first = *notes.first()?;
    let sung = notes.iter().filter(|x| (first..next - 0.9 * s).contains(x));
    let last = sung.copied().fold(first, f32::max) + 0.6 * s;
    let x = own.x + own.half_width + 0.3 * own.half_height;
    let y = own.y + 0.6 * own.half_height;
    let last = last.max(x + LENGTH * own.half_height);
    Some([x, y, last, y + staff.slope_at(own.x) * (last - x)])
}

/// The line between a word and `end`, with the places of both ends. `slope`: that of the staff
fn printed(level: &GrayImage, own: &Syllable, slope: f32, end: f32) -> Option<[f32; 4]> {
    /// How far the line is from the baseline at most, and how far it departs from a straight one
    const DISTANCE: f32 = 0.35;
    const STRAIGHT: f32 = 0.14;
    let x = own.half_height;
    let start = own.x + own.half_width;
    let baseline = |u: f32| own.y + 0.6 * x + slope * (u - own.x);
    let columns = (start - 0.2 * x).max(0.0) as u32..end.clamp(0.0, level.width() as f32) as u32;
    let mut line: Vec<(f32, f32)> = Vec::new();
    for column in columns {
        let u = column as f32 + 0.5;
        let last = line.last().copied();
        if u - last.map_or(start, |l| l.0) > if last.is_some() { SKIP } else { GAP } * x {
            if last.is_some_and(|l| l.0 - line[0].0 >= LENGTH * x) || last.is_none() {
                break;
            }
            // It was only a speck.
            line.clear();
            if u - start > GAP * x {
                break;
            }
        }
        let (middle, reach) = match line.last() {
            Some(l) => (l.1 + slope * (u - l.0), 0.12 * x + 1.0),
            None => (baseline(u), DISTANCE * x),
        };
        line.extend(thin_ink(level, column, middle, reach, x).map(|y| (u, y)));
    }
    let (first, last) = (line.first()?, line.last()?);
    if last.0 - first.0 < LENGTH * x || first.0 - start > GAP * x {
        return None;
    }
    // Letters and curves are not straight.
    let mean = line.iter().map(|p| p.1 - baseline(p.0)).sum::<f32>() / line.len() as f32;
    let near = |p: &&(f32, f32)| (p.1 - baseline(p.0) - mean).abs() <= STRAIGHT * x + 0.5;
    let straight = 10 * line.iter().filter(near).count() >= 9 * line.len();
    let full = line.len() as f32 > 0.8 * (last.0 - first.0);
    (straight && full && mean.abs() < DISTANCE * x).then(|| {
        let y = |u: f32| baseline(u) + mean;
        [first.0, y(first.0), last.0, y(last.0)]
    })
}

/// Middle of a thin line in a column, if there is nothing right above it as in letters
fn thin_ink(level: &GrayImage, column: u32, middle: f32, reach: f32, x: f32) -> Option<f32> {
    /// Smallest darkness, and largest thickness
    const DARK: f32 = 0.2;
    const THIN: f32 = 0.34;
    /// Between which heights above it there is no ink
    const ABOVE: [f32; 2] = [0.3, 0.8];
    let ink = |y: i32| {
        let inside = (0..level.height() as i32).contains(&y);
        inside.then(|| 1.0 - f32::from(level.get_pixel(column, y as u32).0[0]) / 255.0)
    };
    let rows = (middle - reach).floor() as i32..(middle + reach).ceil() as i32;
    let (dark, peak) = rows
        .filter_map(|y| Some((ink(y)?, y)))
        .max_by(|a, b| a.0.total_cmp(&b.0))?;
    if dark < DARK {
        return None;
    }
    let is_line = |y: &i32| ink(*y).is_some_and(|i| i > 0.5 * dark);
    let top = (0..peak).rev().take_while(is_line).last().unwrap_or(peak);
    let bottom = (peak..level.height() as i32).take_while(is_line).last().unwrap_or(peak);
    let middle = (top + bottom + 1) as f32 / 2.0;
    let above = (middle - ABOVE[1] * x) as i32..(middle - ABOVE[0] * x) as i32;
    let clear = above.filter_map(ink).all(|i| i < 0.5 * dark);
    ((bottom + 1 - top) as f32 <= THIN * x + 1.0 && clear).then_some(middle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::Syllabic;
    use image::Luma;

    fn syllable(x: f32) -> Syllable {
        Syllable {
            staff: 0,
            verse: 0,
            text: "in".to_string(),
            syllabic: Syllabic::Single,
            hyphen: false,
            x,
            y: 188.0,
            half_width: 20.0,
            half_height: 20.0,
            head: Some(0),
            score: 1.0,
            manual: false,
            added: false,
            held: None,
            extender: None,
        }
    }

    /// Draws boxes (left, top, right, bottom) and searches the line behind a word that ends at 120 and stands on 200.
    fn found(boxes: &[[u32; 4]], end: f32) -> Option<[f32; 4]> {
        let mut image = GrayImage::from_pixel(400, 300, Luma([255]));
        for b in boxes {
            (b[1]..b[3]).for_each(|y| (b[0]..b[2]).for_each(|x| image.put_pixel(x, y, Luma([90]))));
        }
        printed(&image, &syllable(100.0), 0.0, end)
    }

    #[test]
    fn lines_behind_words_are_found() {
        let line = found(&[[130, 198, 250, 201]], 400.0).unwrap();
        assert!((line[0] - 130.0).abs() < 2.0 && (line[2] - 250.0).abs() < 2.0 && (line[1] - 199.5).abs() < 1.0);
        // It can touch the last letter, and a stem can hide a part of it.
        assert!(found(&[[118, 198, 250, 201]], 400.0).is_some());
        let crossed = found(&[[130, 198, 250, 201], [180, 100, 184, 300]], 400.0).unwrap();
        assert!((crossed[2] - 250.0).abs() < 2.0);
        // It ends in front of the next word.
        assert!(found(&[[130, 198, 250, 201]], 180.0).unwrap()[2] < 181.0);
    }

    #[test]
    fn lines_set_by_hand_end_at_the_last_note() {
        let staff = crate::drawing::Drawing::staff().views()[0].staff.clone();
        let end = |next: f32| until_last_note(&syllable(100.0), &staff, &[95.0, 40.0, 160.0, 220.0], next).unwrap();
        assert!((end(f32::MAX)[2] - 232.0).abs() < 2.0 && (end(225.0)[2] - 172.0).abs() < 2.0);
        // It is there even if the syllable has one note only.
        assert!(end(150.0)[2] > end(150.0)[0] + 10.0 && end(150.0)[0] > 120.0);
    }

    #[test]
    fn other_strokes_are_no_lines_behind_words() {
        // A period, a hyphen, a line far away, a high one, a thick one and the foot of a wide letter
        assert_eq!(found(&[[124, 196, 129, 201]], 400.0), None);
        assert_eq!(found(&[[130, 186, 150, 190]], 400.0), None);
        assert_eq!(found(&[[170, 198, 250, 201]], 400.0), None);
        assert_eq!(found(&[[130, 180, 250, 183]], 400.0), None);
        assert_eq!(found(&[[130, 190, 250, 201]], 400.0), None);
        assert_eq!(found(&[[130, 198, 250, 201], [130, 184, 250, 192]], 400.0), None);
        // An edge that rises
        let steps: Vec<[u32; 4]> = (0..40)
            .map(|i| [130 + 3 * i, 203 - i / 2, 133 + 3 * i, 206 - i / 2])
            .collect();
        assert_eq!(found(&steps, 400.0), None);
    }
}

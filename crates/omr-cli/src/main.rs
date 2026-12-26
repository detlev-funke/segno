//! `segno <images or PDFs>... [output dir] [--turn <n>] [--whole]`: writes the recognized notes as MusicXML, and debug images
//! of the staves. Several pages are joined to one score, and each of them gets its own folder.
//! Sideways photos are turned upright, or by n quarter turns clockwise if that is given. Pages are cut out of photos, also
//! both halves of a double page; with `--whole`, every image is one page.

use image::{DynamicImage, GrayImage, Luma};
use omr_core::{
    Binarization, BinaryImage, Corrections, DewarpOptions, Page, Recognizer, Staff, Verticals, binarize::level,
    cut_pages, debug, dewarp, document_to_musicxml, find_staves, to_musicxml, turned, turns,
};
use omr_pdf::Document;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let turn = args.iter().position(|a| a == "--turn").map(|i| {
        args.remove(i);
        if i < args.len() {
            args.remove(i).parse().ok()
        } else {
            None
        }
    });
    if turn == Some(None) {
        return usage();
    }
    let whole = args
        .iter()
        .position(|a| a == "--whole")
        .map(|i| args.remove(i))
        .is_some();
    // The last one is the output folder unless it is a page as well.
    let out = args.pop_if(|last| !Path::new(last).is_file());
    if args.is_empty() {
        return usage();
    }
    match run(
        &args,
        &PathBuf::from(out.as_deref().unwrap_or("out")),
        turn.flatten(),
        !whole,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("Usage: segno <images or PDFs>... [output dir] [--turn <0..3>] [--whole]");
    ExitCode::from(2)
}

fn run(inputs: &[String], out: &Path, turn: Option<u32>, search: bool) -> Result<(), Box<dyn Error>> {
    let is_pdf = |input: &&String| {
        let extension = Path::new(input).extension();
        extension.is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
    };
    let mut read = Vec::new();
    let mut add = |pages: Vec<GrayImage>, turn| -> Result<(), Box<dyn Error>> {
        for page in &pages {
            let number = read.len() + 1;
            println!("Page {number}");
            read.push(run_page(page, &out.join(format!("page-{number:02}")), turn)?);
        }
        Ok(())
    };
    for input in inputs {
        if is_pdf(&input) {
            let document = Document::open(std::fs::read(input)?)?;
            for i in 0..document.pages() {
                let page = document.page(i).ok_or("a page of the PDF cannot be drawn")?;
                let (pages, turn) = prepared(page, turn, search);
                add(pages, turn)?;
            }
            continue;
        }
        let (pages, turn) = prepared(gray(&image::open(input)?), turn, search);
        if let ([page], 1) = (pages.as_slice(), inputs.len()) {
            run_page(page, out, turn)?;
            return Ok(());
        }
        add(pages, turn)?;
    }
    let pages: Vec<&Page> = read.iter().collect();
    std::fs::write(out.join("score.musicxml"), document_to_musicxml(&pages))?;
    println!("MusicXML of all pages: {}", out.join("score.musicxml").display());
    Ok(())
}

/// The pages of an image, not larger than needed, and how often they have to be turned if that is known.
fn prepared(image: GrayImage, turn: Option<u32>, search: bool) -> (Vec<GrayImage>, Option<u32>) {
    match turn {
        // The pages are where they are once the image is turned.
        Some(turn) if search => (cut_pages(&turned(&image, turn), true), Some(0)),
        _ => (cut_pages(&image, search), turn),
    }
}

/// The image in gray on white paper
fn gray(image: &DynamicImage) -> GrayImage {
    let mut gray = image.to_luma8();
    if image.color().has_alpha() {
        for (Luma([g]), pixel) in gray.pixels_mut().zip(image.to_rgba8().pixels()) {
            let alpha = u32::from(pixel[3]);
            *g = ((u32::from(*g) * alpha + 255 * (255 - alpha)) / 255) as u8;
        }
    }
    gray
}

fn run_page(page: &GrayImage, out: &Path, turn: Option<u32>) -> Result<Page, Box<dyn Error>> {
    let page = turned(page, turn.unwrap_or_else(|| turns(page)));
    std::fs::create_dir_all(out)?;

    let start = Instant::now();
    let level = level(&page, Binarization::Auto);
    let bin = BinaryImage::from_level(&level);
    let staves = find_staves(&page, &level);
    let verticals = Verticals::estimate(&bin, &staves);
    println!("{} staves in {} ms", staves.len(), start.elapsed().as_millis());

    page.save(out.join("0-page.png"))?;
    level.save(out.join("1-level.png"))?;
    bin.to_gray().save(out.join("1-binary.png"))?;
    debug::draw_staves(&page, &staves).save(out.join("2-staves.png"))?;
    std::fs::write(out.join("staves.json"), staves_json(&staves))?;
    for (i, staff) in staves.iter().enumerate() {
        let mid = (staff.x0 + staff.x1) / 2.0;
        println!(
            "  {:2}: x {:.0}–{:.0}, center y {:.0}, staff spacing {:.1} px, confidence {:.2}",
            i + 1,
            staff.x0,
            staff.x1,
            staff.center_y(mid),
            staff.spacing_at(mid),
            staff.confidence,
        );
        let img = dewarp(&page, staff, &verticals, &DewarpOptions::default());
        img.image.save(out.join(format!("3-system-{:02}.png", i + 1)))?;
    }
    let start = Instant::now();
    let none = Corrections::default();
    let mut recognizer = Recognizer::new(&page);
    let mut result = recognizer.run(&none);
    recognizer.read_texts(&mut result, &none);
    println!("{} notes in {} ms", result.heads.len(), start.elapsed().as_millis());
    std::fs::write(out.join("score.musicxml"), to_musicxml(&result))?;
    println!("MusicXML and debug images: {}", out.display());
    Ok(result)
}

/// Detected lines as point sequences in page pixels, for the review page and the ground truth.
fn staves_json(staves: &[Staff]) -> String {
    let staves: Vec<String> = staves
        .iter()
        .map(|s| {
            let lines: Vec<String> = s
                .lines
                .iter()
                .map(|l| {
                    let points: Vec<String> = l.points.iter().map(|(x, y)| format!("[{x:.2},{y:.2}]")).collect();
                    format!("[{}]", points.join(","))
                })
                .collect();
            format!(
                "{{\"x0\":{:.2},\"x1\":{:.2},\"lines\":[\n  {}\n ]}}",
                s.x0,
                s.x1,
                lines.join(",\n  ")
            )
        })
        .collect();
    format!("{{\"staves\":[\n {}\n]}}\n", staves.join(",\n "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::LumaA;

    #[test]
    fn large_images_become_smaller() {
        let size = |width, height| prepared(GrayImage::new(width, height), None, true).0[0].dimensions();
        assert_eq!(size(7000, 3000), (3500, 1500));
        assert_eq!(size(10, 5000), (7, 3500));
        assert_eq!(size(3500, 200), (3500, 200));
    }

    #[test]
    fn transparent_paper_is_white() {
        let image = image::ImageBuffer::from_fn(2, 1, |x, _| LumaA([0, if x == 0 { 0 } else { 255 }]));
        assert_eq!(gray(&DynamicImage::ImageLumaA8(image)).into_raw(), [255, 0]);
    }

    #[test]
    fn a_double_page_gives_two_folders_and_one_score() {
        let page = |name| {
            let path = format!("{}/../../testdata/fixtures/{name}.png", env!("CARGO_MANIFEST_DIR"));
            image::open(path).unwrap().into_luma8()
        };
        let folder = std::env::temp_dir().join(format!("segno-double-page-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut table = GrayImage::from_pixel(3700, 2800, Luma([90]));
        for (name, x) in [("duet-1", 190), ("duet-2", 1844)] {
            image::imageops::replace(&mut table, &page(name), x, 230);
        }
        let photo = folder.join("photo.png");
        table.save(&photo).unwrap();
        let files = |search| {
            let out = folder.join(format!("out-{search}"));
            run(&[photo.display().to_string()], &out, None, search).unwrap();
            [
                "page-01/score.musicxml",
                "page-02/score.musicxml",
                "page-03",
                "score.musicxml",
            ]
            .map(|f| out.join(f).exists())
        };
        let found = [files(true), files(false)];
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, [[true, true, false, true], [false, false, false, true]]);
    }
}

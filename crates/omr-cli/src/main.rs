//! `segno <image or PDF> [output dir] [--turn <n>]`: writes the recognized notes as MusicXML, and debug images of the
//! staves. Each page of a PDF gets its own folder.
//! Sideways photos are turned upright, or by n quarter turns clockwise if that is given.

use image::GrayImage;
use omr_core::{
    Binarization, BinaryImage, DewarpOptions, Staff, Verticals, binarize::level, debug, dewarp, find_staves, recognize,
    to_musicxml, turned, turns,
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
    let (input, out) = match args.as_slice() {
        _ if turn == Some(None) => return usage(),
        [input] => (input, "out"),
        [input, out] => (input, out.as_str()),
        _ => return usage(),
    };
    match run(input, PathBuf::from(out), turn.flatten()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("Usage: segno <image or PDF> [output dir] [--turn <0..3>]");
    ExitCode::from(2)
}

fn run(input: &str, out: PathBuf, turn: Option<u32>) -> Result<(), Box<dyn Error>> {
    let pdf = Path::new(input)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    if !pdf {
        return run_page(&image::open(input)?.into_luma8(), out, turn);
    }
    let document = Document::open(std::fs::read(input)?)?;
    for i in 0..document.pages() {
        let page = document.page(i).ok_or("a page of the PDF cannot be drawn")?;
        println!("Page {}", i + 1);
        run_page(&page, out.join(format!("page-{:02}", i + 1)), turn)?;
    }
    Ok(())
}

fn run_page(page: &GrayImage, out: PathBuf, turn: Option<u32>) -> Result<(), Box<dyn Error>> {
    let page = turned(page, turn.unwrap_or_else(|| turns(page)));
    std::fs::create_dir_all(&out)?;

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
    let result = recognize(&page);
    println!("{} notes in {} ms", result.heads.len(), start.elapsed().as_millis());
    std::fs::write(out.join("score.musicxml"), to_musicxml(&result))?;
    println!("MusicXML and debug images: {}", out.display());
    Ok(())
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

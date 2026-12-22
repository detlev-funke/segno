//! `segno <image> [output dir]`: writes the recognized notes as MusicXML, and debug images of the staves.

use omr_core::{
    Binarization, DewarpOptions, Staff, Verticals, binarize, debug, detect_staves, dewarp, recognize, to_musicxml,
};
use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (input, out) = match args.as_slice() {
        [input] => (input, "out"),
        [input, out] => (input, out.as_str()),
        _ => {
            eprintln!("Usage: segno <image> [output dir]");
            return ExitCode::from(2);
        }
    };
    match run(input, PathBuf::from(out)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(input: &str, out: PathBuf) -> Result<(), Box<dyn Error>> {
    let page = image::open(input)?.into_luma8();
    std::fs::create_dir_all(&out)?;

    let start = Instant::now();
    let bin = binarize(&page, Binarization::Auto);
    let staves = detect_staves(&bin);
    let verticals = Verticals::estimate(&bin, &staves);
    println!("{} staves in {} ms", staves.len(), start.elapsed().as_millis());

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

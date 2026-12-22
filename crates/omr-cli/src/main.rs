//! `segno <bild> [ausgabeordner]` – erkennt Notensysteme und schreibt Debug-Bilder.

use omr_core::{Binarization, DewarpOptions, binarize, debug, detect_staves, dewarp};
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
            eprintln!("Aufruf: segno <bild> [ausgabeordner]");
            return ExitCode::from(2);
        }
    };
    match run(input, PathBuf::from(out)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Fehler: {e}");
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
    println!("{} Notensysteme in {} ms", staves.len(), start.elapsed().as_millis());

    bin.to_gray().save(out.join("1-binaer.png"))?;
    debug::draw_staves(&page, &staves).save(out.join("2-linien.png"))?;
    for (i, staff) in staves.iter().enumerate() {
        let mid = (staff.x0 + staff.x1) / 2.0;
        println!(
            "  {:2}: x {:.0}–{:.0}, Mitte y {:.0}, Linienabstand {:.1} px, Vertrauen {:.2}",
            i + 1,
            staff.x0,
            staff.x1,
            staff.center_y(mid),
            staff.spacing_at(mid),
            staff.confidence,
        );
        let img = dewarp(&page, staff, &DewarpOptions::default());
        img.image.save(out.join(format!("3-system-{:02}.png", i + 1)))?;
    }
    println!("Debug-Bilder: {}", out.display());
    Ok(())
}

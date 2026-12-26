//! `cargo run -p omr-wasm --example page_json -- <image>...`: writes `<image>.json` with the recognized symbols and
//! `<image>.upright.jpg`, for the overlay in `tools/testdata/overlay.mjs`. Each image is one page and stays as large as it is.

use omr_core::{Corrections, Recognizer, turned, turns};
use std::sync::Mutex;

fn main() {
    let todo = Mutex::new(std::env::args().skip(1).rev().collect::<Vec<_>>());
    let next = || todo.lock().unwrap().pop();
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..cores {
            scope.spawn(|| {
                while let Some(path) = next() {
                    let image = image::open(&path).expect("image").into_luma8();
                    let image = turned(&image, turns(&image));
                    let start = std::time::Instant::now();
                    let mut open = Recognizer::new(&image);
                    let mut page = open.run(&Corrections::default());
                    open.read_texts(&mut page, &Corrections::default());
                    let off = page
                        .rhythm
                        .measures
                        .iter()
                        .filter(|m| m.fit == omr_core::Fit::Wrong)
                        .count();
                    println!(
                        "{path}: {} staves, {} notes, {off} of {} measures do not add up, {} ms",
                        page.staves.len(),
                        page.heads.len(),
                        page.rhythm.measures.len(),
                        start.elapsed().as_millis()
                    );
                    std::fs::write(format!("{path}.json"), omr_wasm::to_json(&page)).expect("JSON file");
                    let file = std::fs::File::create(format!("{path}.upright.jpg")).expect("JPEG file");
                    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(file, 60);
                    image.write_with_encoder(encoder).expect("JPEG file");
                }
            });
        }
    });
}

//! `review_pages <jobs.json>`: reads pages of PDF files and photos like the app does, for `tools/testdata/review-all.py`.
//! Each job is `[file, page, out]`; the page counts from 0, in a PDF or on a photo that can show two of them. Writes
//! `<out>.json` with everything that was recognized, and `<out>.png`, the upright page.

use image::GrayImage;
use omr_core::{Corrections, Recognizer, cut_pages, turned, turns};
use std::sync::Mutex;

fn open(file: &str, page: usize) -> GrayImage {
    if file.to_lowercase().ends_with(".pdf") {
        let document = omr_pdf::Document::open(std::fs::read(file).expect("PDF file")).expect("PDF");
        return document.page(page).expect("page of the PDF");
    }
    let image = image::open(file).expect("image").into_luma8();
    cut_pages(&image, true).swap_remove(page)
}

fn main() {
    let list = std::env::args().nth(1).expect("usage: review_pages <jobs.json>");
    let list = std::fs::read(list).expect("list of jobs");
    let mut jobs: Vec<(String, usize, String)> = serde_json::from_slice(&list).expect("[[file, page, out]]");
    jobs.reverse();
    let jobs = Mutex::new(jobs);
    let next = || jobs.lock().unwrap().pop();
    // One core stays free.
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..(cores - 1).max(1) {
            scope.spawn(|| {
                while let Some((file, page, out)) = next() {
                    let image = open(&file, page);
                    let image = turned(&image, turns(&image));
                    let mut open = Recognizer::new(&image);
                    let mut read = open.run(&Corrections::default());
                    open.read_texts(&mut read, &Corrections::default());
                    image.save(format!("{out}.png")).expect("PNG file");
                    // Last, because it shows that the page is complete.
                    std::fs::write(format!("{out}.json"), omr_wasm::to_json(&read)).expect("JSON file");
                    println!("{out}: {} notes, {} lines of text", read.heads.len(), read.texts.len());
                }
            });
        }
    });
}

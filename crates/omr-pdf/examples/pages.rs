//! `cargo run -p omr-pdf --example pages -- <file.pdf> <prefix>`: writes the pages as PNG files.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, prefix] = args.as_slice() else {
        panic!("usage: pages <file.pdf> <prefix>");
    };
    let start = std::time::Instant::now();
    let document = omr_pdf::Document::open(std::fs::read(file).expect("readable file")).expect("PDF");
    for i in 0..document.pages() {
        let page = document.page(i).expect("page");
        println!(
            "page {}: {} x {}, {} ms",
            i + 1,
            page.width(),
            page.height(),
            start.elapsed().as_millis()
        );
        page.save(format!("{prefix}{:02}.png", i + 1)).expect("PNG file");
    }
}

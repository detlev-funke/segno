//! Schreibt die verzerrten Testseiten zur Sichtkontrolle: `cargo run -p omr-testkit --example distort -- <fixture> <ordner>`
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, out] = args.as_slice() else {
        eprintln!("Aufruf: distort <fixture> <ordner>");
        std::process::exit(2);
    };
    for (case, distort) in omr_testkit::CASES {
        let path = format!("{out}/{name}-{case}.png");
        distort(omr_testkit::load(name)).image.save(&path).expect("speichern");
        println!("{path}");
    }
}

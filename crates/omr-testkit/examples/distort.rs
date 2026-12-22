//! Writes the distorted test pages for visual checks: `cargo run -p omr-testkit --example distort -- <fixture> <dir>`
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, out] = args.as_slice() else {
        eprintln!("Usage: distort <fixture> <dir>");
        std::process::exit(2);
    };
    for (case, distort) in omr_testkit::CASES {
        let path = format!("{out}/{name}-{case}.png");
        distort(omr_testkit::load(name)).image.save(&path).expect("save");
        println!("{path}");
    }
}

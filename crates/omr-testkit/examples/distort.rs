//! Writes distorted test pages for visual checks: `cargo run -p omr-testkit --example distort -- <fixture> <dir>`
//! for all cases, or `… -- <fixture> <case> <file>` for one, as PNG or JPEG.
use omr_testkit::{CASES, HARDER, load};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [name, out] => {
            for (case, distort) in CASES {
                let path = format!("{out}/{name}-{case}.png");
                distort(load(name)).image.save(&path).expect("save");
                println!("{path}");
            }
        }
        [name, case, file] => {
            let (_, distort) = CASES.iter().chain(&HARDER).find(|c| c.0 == case).expect("unknown case");
            distort(load(name)).image.save(file).expect("save");
        }
        _ => {
            eprintln!("Usage: distort <fixture> <dir> | distort <fixture> <case> <file>");
            std::process::exit(2);
        }
    }
}

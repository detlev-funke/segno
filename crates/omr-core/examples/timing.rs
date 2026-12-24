//! Processor time of the recognition and a checksum of everything found, to compare versions of the program:
//! `cargo run --release -p omr-core --example timing -- <page.png>...`
//!
//! The time does not depend on other programs that are running (Linux only).
use omr_core::{Corrections, Recognizer};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Seconds this thread was running.
fn seconds() -> f64 {
    let stat = std::fs::read_to_string("/proc/thread-self/schedstat").expect("Linux");
    stat.split(' ').next().unwrap().parse::<f64>().unwrap() / 1e9
}

fn main() {
    let mut sum = 0.0;
    for path in std::env::args().skip(1) {
        let image = image::open(&path).expect("page").to_luma8();
        let t = [seconds()];
        let mut page = Recognizer::new(&image);
        let t = [t[0], seconds()];
        let found = page.run(&Corrections::default());
        let t = [t[0], t[1], seconds()];
        page.run(&Corrections::default());
        let again = seconds() - t[2];
        let mut hash = DefaultHasher::new();
        format!("{found:?}").hash(&mut hash);
        let name = path.rsplit('/').next().unwrap();
        println!(
            "{name:16} {:6.2} s open {:6.2} s read {again:6.2} s again  {:016x}",
            t[1] - t[0],
            t[2] - t[1],
            hash.finish()
        );
        sum += t[2] - t[0];
    }
    println!("total {sum:.2} s");
}

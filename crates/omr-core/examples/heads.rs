//! Visual check of the noteheads: `cargo run --release -p omr-core --example heads -- <page> [case] <output.png>`
use image::{Rgb, RgbImage, imageops};
use omr_core::{
    Binarization, BinaryImage, clean_staves, detect_accidentals, detect_barlines, detect_dynamics, detect_heads,
    detect_staves, level,
};
use omr_testkit::{CASES, load, load_real};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let page = match args.as_slice() {
        [name, _] => load_real().into_iter().find(|p| p.0 == *name).expect("real page").1,
        [name, case, _] => CASES.iter().find(|c| c.0 == case).expect("case").1(load(name)),
        _ => panic!("Usage: heads <page> [case] <output.png>"),
    };
    let gray = level(&page.image, Binarization::Auto);
    let bin = BinaryImage::from_level(&gray);
    let staves = detect_staves(&bin);
    // Staff images without lines, one below the other; heads green, barlines red, truth as blue dots
    let clean = clean_staves(&gray, &staves);
    let barlines = detect_barlines(&clean);
    let found = detect_heads(
        &clean,
        &barlines,
        &detect_dynamics(&clean),
        &detect_accidentals(&clean, &barlines),
    );
    let width = clean.iter().map(|c| c.ink.width()).max().unwrap_or(1) as u32;
    let height: u32 = clean.iter().map(|c| c.ink.height() as u32 + 8).sum();
    let mut out = RgbImage::from_pixel(width, height, Rgb([255, 255, 255]));
    let mut top = 0;
    for (i, c) in clean.iter().enumerate() {
        let (w, h) = (c.ink.width() as u32, c.ink.height() as u32);
        let mut img = RgbImage::from_fn(w, h, |x, y| {
            let (x, y) = (x as usize, y as usize);
            Rgb(if c.ink.get(x, y) {
                [60, 60, 60]
            } else if c.solid.get(x, y) {
                [255, 190, 120]
            } else {
                [255, 255, 255]
            })
        });
        let mut dot = |x: f32, y: f32, r: i32, color: [u8; 3]| {
            // Find the page point in the staff image: x via to_page, y via the step
            let u = (0..w).min_by(|&a, &b| {
                let d = |u: u32| (c.geometry.to_page(u as f32 + 0.5, y).0 - x).abs();
                d(a).total_cmp(&d(b))
            });
            let u = u.unwrap() as i32;
            for dy in -r..=r {
                for dx in -r..=r {
                    let (px, py) = (u + dx, y as i32 + dy);
                    if px >= 0 && py >= 0 && (px as u32) < w && (py as u32) < h {
                        img.put_pixel(px as u32, py as u32, Rgb(color));
                    }
                }
            }
        };
        for t in found.iter().filter(|t| t.staff == i) {
            dot(t.x, c.step_y(t.step), 4, [0, 170, 60]);
        }
        for b in barlines.iter().filter(|b| b.staff == i) {
            (-9..=9).for_each(|k| dot(b.x, c.step_y(k), 3, [220, 30, 30]));
        }
        for t in page.heads.iter().filter(|t| t.staff == i) {
            dot(t.x, c.step_y(t.step), 1, [30, 80, 255]);
        }
        imageops::overlay(&mut out, &img, 0, top);
        top += h as i64 + 8;
    }
    out.save(args.last().unwrap()).expect("save");
}

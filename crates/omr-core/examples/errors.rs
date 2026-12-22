//! Draws the remaining errors onto the page: `cargo run --release -p omr-core --example errors -- <page> [case] <output.png>`
//!
//! Green: correct. Red: missing. Orange: spurious. Purple: right position, but half/quarter/whole mixed up.
//! Blue: barlines. Boxes: accidentals (magenta) and dynamics (cyan).
use image::{Rgb, RgbImage, imageops};
use omr_core::{
    Binarization, BinaryImage, HeadKind, assign_accidentals, clean_staves, detect_accidentals, detect_barlines,
    detect_dynamics, detect_heads, detect_staves, level,
};
use omr_testkit::{CASES, TruthKind, load, load_real};

const ZOOM: u32 = 2;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let page = match args.as_slice() {
        [name, _] => load_real().into_iter().find(|p| p.0 == *name).expect("real page").1,
        [name, case, _] => CASES.iter().find(|c| c.0 == case).expect("case").1(load(name)),
        _ => panic!("Usage: errors <page> [case] <output.png>"),
    };
    let gray = level(&page.image, Binarization::Auto);
    let staves = detect_staves(&BinaryImage::from_level(&gray));
    let views = clean_staves(&gray, &staves);
    let bars = detect_barlines(&views);
    let dynamics = detect_dynamics(&views);
    let signs = detect_accidentals(&views, &bars);
    let mut found = detect_heads(&views, &bars, &dynamics, &signs);
    let signs = assign_accidentals(&mut found, signs, &views);

    let (w, h) = page.image.dimensions();
    let big = imageops::resize(&page.image, w * ZOOM, h * ZOOM, imageops::FilterType::Triangle);
    let mut out = RgbImage::from_fn(w * ZOOM, h * ZOOM, |x, y| Rgb([big.get_pixel(x, y)[0]; 3]));
    let mut ring = |x: f32, y: f32, r: f32, width: f32, color: [u8; 3]| {
        let (cx, cy, r) = (x * ZOOM as f32, y * ZOOM as f32, r * ZOOM as f32);
        let reach = (r + width + 1.0) as i32;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let (px, py) = (cx as i32 + dx, cy as i32 + dy);
                let d = (dx as f32).hypot(dy as f32);
                if (r..r + width).contains(&d)
                    && px >= 0
                    && py >= 0
                    && px < out.width() as i32
                    && py < out.height() as i32
                {
                    out.put_pixel(px as u32, py as u32, Rgb(color));
                }
            }
        }
    };
    let s = |staff: usize, x: f32| staves[staff].spacing_at(x);
    for b in &bars {
        (0..60).for_each(|i| {
            ring(
                b.x,
                staves[b.staff].y_at(-2.6 + i as f32 * 5.2 / 59.0, b.x),
                0.0,
                2.5,
                [30, 110, 255],
            )
        });
    }
    let mut frame = |x0: f32, y0: f32, x1: f32, y1: f32, color: [u8; 3]| {
        for i in 0..=40 {
            let t = i as f32 / 40.0;
            let (x, y) = (x0 + t * (x1 - x0), y0 + t * (y1 - y0));
            [(x, y0), (x, y1), (x0, y), (x1, y)]
                .iter()
                .for_each(|p| ring(p.0, p.1, 0.0, 1.5, color));
        }
    };
    for a in &signs {
        let w = a.half_width + 2.0;
        frame(
            a.x - w,
            a.y - a.above - 2.0,
            a.x + w,
            a.y + a.below + 2.0,
            [220, 0, 200],
        );
    }
    for d in &dynamics {
        let (w, h) = (d.half_width + 2.0, d.half_height + 2.0);
        frame(d.x - w, d.y - h, d.x + w, d.y + h, [0, 170, 190]);
    }
    let mut counts = [0; 3];
    for t in &page.heads {
        let s = s(t.staff, t.x);
        let hit = found
            .iter()
            .position(|h| h.staff == t.staff && h.step == t.step && (h.x - t.x).abs() < 0.6 * s);
        let Some(i) = hit else {
            counts[0] += 1;
            ring(t.x, t.y, 1.0 * s, 5.0, [230, 20, 30]);
            continue;
        };
        let kind = found.swap_remove(i).kind[0].value;
        let right = matches!(
            (t.kind, kind),
            (TruthKind::Filled, HeadKind::Filled)
                | (TruthKind::Hollow, HeadKind::Hollow)
                | (TruthKind::Whole, HeadKind::Whole)
        );
        if right {
            ring(t.x, t.y, 0.0, 0.22 * s * ZOOM as f32, [0, 170, 70]);
        } else {
            counts[1] += 1;
            ring(t.x, t.y, 1.0 * s, 5.0, [160, 40, 220]);
        }
    }
    for h in &found {
        counts[2] += 1;
        ring(h.x, h.y, 1.0 * s(h.staff, h.x), 5.0, [255, 140, 0]);
    }
    println!(
        "{} missing, {} wrong kind, {} spurious",
        counts[0], counts[1], counts[2]
    );
    out.save(args.last().unwrap()).expect("save");
}

# segno

Recognizes printed sheet music with classic image processing and rules, **without ML**. The goal is MusicXML,
in the browser (WASM) and in an app. The concept is described in [docs/OMR-DESIGN.md](docs/OMR-DESIGN.md).

**Status:** milestone 2 – staves, straightening, barlines, accidentals, dynamics, noteheads with their pitch step.
Rests, flags, beams and dots are still missing, and so is the MusicXML output.

## Layout

| Path | Content |
|---|---|
| `crates/omr-core` | Recognition, without file I/O, meant to build for WASM too |
| `crates/omr-cli` | Command line tool `segno` with debug images |
| `crates/omr-testkit` | Loads test pages and distorts them (rotation, curl, perspective, noise, shadow) |
| `testdata/fixtures` | Synthetic pages: MusicXML, PNG and the true positions of lines, barlines and heads |
| `testdata/private` | Real scans and photos, not checked in because they may be copyrighted |
| `tools/testdata` | Generates the fixtures with Verovio: `npm install && npm run generate` |

## Usage

```bash
cargo run --release --bin segno -- page.jpg out
```

Writes the binary image, the detected lines as an overlay and each straightened staff to `out/`.

```bash
cargo test --workspace
```

Draws what is still wrong on a test page:

```bash
cargo run --release -p omr-core --example errors -- piano scan errors.png
```

## Third-party material

The letter and symbol shapes in `crates/omr-core/src/glyphs.rs` are drawn from the music font
[Leipzig](https://github.com/rism-digital/leipzig), SIL Open Font License 1.1.

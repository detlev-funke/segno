# segno

Turns printed (and, to some extent, handwritten) sheet music into MusicXML with classic image processing and rules, **without ML**, in the browser
(WASM) and later in an app. [Try it](https://detlev-funke.github.io/segno/) with your own scan, photo or PDF. The concept is described in [docs/OMR-DESIGN.md](docs/OMR-DESIGN.md).

**Status:** staves and systems, clefs, key and time signatures, barlines, accidentals, dynamics, breath marks, pedal marks, rests, notes in up
to two voices per staff, ties, slurs (also dashed ones), hairpins, octave lines (8va), articulations, fermatas, arpeggios, trills
and tremolos between two whole notes (the last six not on pages written by hand). The length of the measures is used to check and correct the note values.
Printed lyrics are read by comparing them with the letters of some free book fonts and assigned to the notes; expect wrong
letters in small or worn print. Chord symbols above the staves are read in the same way, with English or German names of the
notes, and written as harmonies. The usual words for tempo and expression, such as "Allegro", "a tempo", "cresc." or "dim. senza rit.",
are found beside the staves, and so are speeds such as "♩ = 60" and rehearsal marks in a frame; other words are left out. The usual names of voices and instruments in front of the first line, such as "S" above "A" or
"Piano", are read and name the instruments. Fingerings, the small digits 1 to 5 at notes, are read in prints. Grace notes are found with and without a slash. Repeats are read with their first and second
endings, segno, coda, D.C., D.S. and Fine, and so are new clefs, keys and time signatures in the middle of a line. Several
pages become one score: the measures and instruments go on, also if some instruments are not printed in every line, and ties,
slurs and endings may reach over the end of a line or page. Still missing: handwritten lyrics, chord symbols and words except for "da capo".

## Correcting a page

On the web page, every step of the recognition can be corrected by hand: staves, barlines, clefs, key and time
signatures, accidentals, rests, dynamics, breath marks, pedal marks, notes, articulations, arpeggios, brackets in front of chords, trills, tremolos, fermatas, fingerings, ties, slurs, hairpins, octave
lines, lyrics,
chord symbols, tempo and expression, clef and key changes, endings, and the signs and words for repeats. Symbols are moved by drag and drop.
The new notes lie exactly on the printed ones; the original can be faded or hidden, and there is a view with a new layout, too. Colors can show how sure the recognition is about every
symbol, see `crates/omr-core/src/confidence.rs`: what the shape says, and above all whether the measure adds up. A
correction refers to a place on the page and is applied right after the step it belongs to, so the later steps build on
it and earlier corrections stay valid, see `crates/omr-core/src/corrections.rs`. They are kept in the browser.

## Layout

| Path | Content |
|---|---|
| `crates/omr-core` | Recognition, without file I/O, meant to build for WASM too |
| `crates/omr-pdf` | Draws the pages of PDF files, for the command line and the browser |
| `crates/omr-cli` | Command line tool `segno`: MusicXML and debug images |
| `crates/omr-wasm`, `web` | Web page that runs the recognition in the browser, with the editor |
| `crates/omr-testkit` | Loads test pages and distorts them (rotation, curl, perspective, noise, shadow) |
| `testdata/fixtures` | Synthetic pages: MusicXML, PNG and the true positions of lines, barlines and heads |
| `testdata/private` | Real scans and photos, not checked in because they may be copyrighted |
| `tools/testdata` | Generates the fixtures with Verovio: `npm install && npm run generate` |
| `crates/omr-core/src/letters.bin`, `chord_letters.bin` | Letter shapes for lyrics and chord symbols, drawn from fonts, under the [SIL Open Font License](crates/omr-core/src/letters.LICENSE), see `tools/testdata/letters.mjs` |

## Usage

```bash
cargo run --release --bin segno -- page.jpg out
```

Images and PDF files work. Writes the notes to `out/score.musicxml`, and the binary image, the detected lines as an overlay and
each straightened staff as debug images. Several images, or the pages of a PDF, are the pages of one piece: each gets its own
folder, and `out/score.musicxml` contains all of them.

```bash
cargo run --release --bin segno -- page-1.jpg page-2.jpg out
```

Pages are cut out of photos and straightened, and a photo of a double page is two pages. With `--whole`, every image is one page.

The web page does the same: open several images at once or a PDF, correct each page, and download them as one score. There,
the corners of a page can also be moved by hand.

```bash
cargo test --workspace
```

Draws what is still wrong on a test page:

```bash
cargo run --release -p omr-core --example errors -- piano scan errors.png
```

Builds the browser version into `dist/`; a local web server such as `python3 -m http.server -d dist` shows it:

```bash
tools/build-web.sh
```

The same files are a library for other websites: `recognize` reads images and PDF files, `edit` also lets the user correct the notes
in a dialog, and `<segno-editor>` is the whole editor as an element, see [docs/EMBEDDING.md](docs/EMBEDDING.md).
For coding agents that use segno in another project, there is [docs/HOWTO-AGENTS.md](docs/HOWTO-AGENTS.md).

Every push runs the tests, see `.github/workflows/pages.yml`. A release needs a new `version` in `Cargo.toml` and a section
about it in [CHANGELOG.md](CHANGELOG.md): once that is on `main` and the tests pass, this page is deployed to GitHub Pages, and
the [release](https://github.com/detlev-funke/segno/releases) is created with its tag, the changes, the page as a ZIP file and the
library as an npm package.
In the repository settings, *Pages → Source* has to be set to *GitHub Actions* once.

Draws the recognized notation on top of the original pages, as one HTML file:

```bash
cargo run --release -p omr-wasm --example page_json -- page.jpg
```

```bash
node tools/testdata/overlay.mjs review.html "Title" page.jpg
```

## License

segno is free to use, change and share under the [MIT license](LICENSE). That does not cover the following parts.

### Third-party material

The letter and symbol shapes in `crates/omr-core/src/glyphs.rs` and `web/shapes.js` are drawn from the music font
[Leipzig](https://github.com/rism-digital/leipzig), SIL Open Font License 1.1.
The web page engraves the result with [Verovio](https://www.verovio.org), LGPL 3, which is copied unchanged from its npm
package when the page is built. PDF files are drawn by [hayro](https://github.com/LaurenzV/hayro), Apache 2.0 or MIT.

# Optical music recognition (OMR): design

Goal: recognize printed sheet music directly in the browser and in an app, **without ML models**, using only classic image processing and rules. The output is MusicXML.

## Constraints

- **Language:** Rust, one shared core (`omr-core`)
  - Browser: as WASM via `wasm-bindgen` / `wasm-pack`
  - App: native, e.g. Flutter via `flutter_rust_bridge` (still open)
- **No ML.** Recognition uses image processing, template matching and rules. Uncertainty is resolved with probabilities and constraints.
- **Crates (proposal):** `image`, `imageproc` (thresholds, connected components, template matching), `wasm-bindgen`
- **Display/output:** generate MusicXML, render it in the browser with Verovio (npm WASM package)

## Core ideas

1. **Staves are detected locally**, not globally. The staff spacing is measured along the staff (s(x)), then each staff is straightened.
2. **The measure sum serves as error correction.** Classification returns candidates with probabilities instead of fixed decisions. For each measure, a solver picks the most probable combination that fits the time signature.

## Pipeline

### 1. Preprocessing
- Grayscale, then binarization: Otsu for scans, Sauvola (adaptive) for photos
- Photos out of focus are sharpened first (Richardson-Lucy, with the blur measured at the symbols on the staves)
- Photos: find one or two pages, cut them out of the original and rectify them with a homography. The staves are the strongest evidence: staves that share a margin are one page. From there, straight edges are searched outwards on each side: the end of the paper on the image without its ink, the fold on the image with it. Where there is no edge, the page goes on to the border of the image, because nothing may be lost. An image that is filled by its page is not cut.
- The size of a page follows from its staves: a staff spacing of 13 pixels is read best. Pages of photos are made smaller to that size. Images that are not cut stay as they are, pixel by pixel, up to a spacing of 15. Nothing is enlarged, and no side is longer than 3500 pixels.

### 2. Local staff detection
- Divide the image into narrow vertical strips
- For each strip: vertical run lengths / projection profile, then look for groups of **5 roughly equidistant peaks**. The equal-distance condition filters out text, beams and dirt.
- Line thickness = most frequent black vertical run length, staff spacing = most frequent white one (locally per strip)
- Link the matches of neighboring strips (tracking with a continuity condition). Each line becomes a polyline/spline, plus s(x) per staff.

### 3. Straightening the staves
- Sample the image along the line curves, which gives a straight staff image with constant staff spacing
- All further steps work on these normalized staff images. Sizes are always given relative to the staff spacing.

### 4. Removing the lines
- Delete only pixels whose vertical run is ≤ line thickness (+ tolerance). Symbols that cross the line stay intact.

### 5. Symbol segmentation
- Connected components give bounding boxes
- Vertical projection profile for stems and barlines (barline = full staff height)

### 6. Classification → candidates with probabilities
- Notehead: height ≈ 1 staff spacing, oval aspect ratio. Filled/hollow by fill ratio.
- Copies of copies have black heads full of white pores, which look neither filled nor hollow. If the pores make up more
  than 3 % of the heads found at first, everything but the text is read again from a page without them, and other heads on
  the stem of a clear one may be more ragged. Clean prints must not be filled: it closes the holes of half notes and flats.
- Beams: thick, slanted components. Their number = eighths/sixteenths/…
- Flags, dots, accidentals, clefs, rests: template matching
- **Templates:** glyphs from the SMuFL font **Bravura** (SIL OFL), scaled to the measured staff spacing
- The result is **not** a fixed class, but e.g. `filled 0.7 / hollow 0.3`
- **Pages written by hand** are recognized by their small noteheads, which vary in size. There, templates do not fit:
  - Search round heads first, wherever they are, filled ones and rings
  - Then give each stem the head near its end, even if they do not touch. Two voices can share one stroke.
  - Find sharps and naturals by how their strokes lie. A clear head with a stem wins over a doubtful sign.

### 7. Pitch
- y position of the notehead in half staff spacings, plus clef, key signature and accidentals (valid until the end of the measure)

### 8. Rhythm solver (time signature constraint)
- For each measure (separated by barlines) and each voice: find the combination of candidates whose durations add up to the time signature, with the highest total probability
- Search by backtracking or DP, only over uncertain symbols
- Additional constraints:
  - Beam groups usually start on beats
  - Notes of a chord (shared stem) have the same duration
- Special cases:
  - Several voices per staff: separate the voices first, e.g. by stem direction
  - Triplets (the "3" is often printed only for the first group)
  - Pickup and final measures are incomplete on purpose
  - Whole rest = full measure in every time signature
  - Grace notes do not count
  - Time signature changes; several pieces on one page each have their own
  - Two errors can cancel each other out. Flag measures whose probability is close.

### 9. Ties and slurs
- Searched last, because all other symbols are known by then and can be masked
- Ties: a flat arch between two neighboring heads of the same pitch, compared with a template
- Slurs: thin strokes that follow a parabola, continued across the staff lines, then connected to the closest chords
- At the end of a line, both halves are joined. Very short halves only count if the other one is there, too
- Several curves between the same two chords belong to different notes, the outermost curve to the outermost notes
- A tie can also come from the left if the system before ends with a repeat or the end of a part (second ending, coda)
- A curve between two notes of the same pitch is a tie even if a second voice moves in between. That voice begins while the
  first note still sounds, which its small distance to that note shows

### 10. Chord symbols
- Ink above a system with small gaps is a candidate. It is read as a whole with the letters of a few fonts, but only as
  something a chord symbol can be: root, accidental, one of the usual endings, bass note
- Font, size and thickness are those that explain the best candidates of the page; the shapes are then learned from the page
- C and G, E and F are told apart by comparing all of them: the same letters look the same everywhere on a page
- Read early, so that their letters are not taken for accidentals, dynamics, notes or lyrics
- `H` or small letters on a page mean German names: `H` is B, `B` is B flat, `a` is A minor

### 11. Articulations and fermatas
- Searched when the notes are known: small shapes that stand alone, directly above or below a head or the end of its stem
- The shape alone is not enough: dots of an i, hyphens, single letters, ledger lines and the dots of dotted notes have to
  be told apart by what is around them
- Trills: the letters "tr" above a note, compared with a template, without other letters beside them
- Tremolos: two to four thick strokes between two notes without stems. Both notes have the shape of the time that they take
  together

### 12. Tempo and expression
- Last, on the paper that no other symbol needs: words above and below the staves are compared with a list of the usual terms
- A term is only right if its letters explain the word nearly as well as any row of letters does, and clearly better than every
  other term. Words like "sotto" only count beside others that they usually stand with
- The names of voices, such as "Sopranos and Altos", are also read in capital letters, large and small ones. Initials like
  "S." and "B." are only right if other voices stand at the same place of another staff, in their order. All of them are
  words above the staff
- The names to the left of the first system are compared in the same way with those of voices and instruments. One is only
  right if all of its lines can be read. An initial (S, A, T, B, perhaps with a number) is compared with the shapes of all
  capital letters in its own size, and only counts if others in this order stand beside the staves. The lines keep their place
  as texts of the page, and make the name of the instrument, one line for each voice
- What stands within a sentence, a name or a heading is left out: a wrong word is worse than a missing one
- The same words are printed in the same way everywhere on a page: others that look like a word that was read are the same,
  even if they cannot be read alone. A part of them may touch a slur or reach into the staff
- Speeds such as "♩ = 60" are only read as a whole, from the note and the equals sign to the last digit. The stem of the
  note may be broken, and two digits may touch
- Rehearsal marks are a number or a single letter in a frame: four whole lines with nothing else inside

### 13. Fingerings
- All digits for the fingers on a page have the same font and size. So clear ones that touch nothing tell the style first: at
  least two different digits, upright, because the numbers of tuplets are usually slanted. Without that, there are none
- The font is softened until it looks like the page. Where even that is not enough, a 2 looks like a 3, so there are none
- These samples and the font together show how each digit looks on this page, and only this is searched around the notes
- Stems, heads, staff lines, ledger lines, barlines and slurs hide a part of some digits. Hidden pixels count neither for nor
  against a digit, but enough of it has to be visible, most of all for a 1, which is hardly more than a stroke
- Digits above each other belong to the notes of a chord in the same order, two side by side are a change of the finger

### 14. Output
- Generate MusicXML
- Mark uncertain places so that the UI can highlight them

## Data model (sketch)

```rust
struct Staff { lines: [Polyline; 5], spacing: Vec<(f32 /*x*/, f32 /*s*/)> }

enum Glyph { NoteHead, Stem, Beam, Flag, Dot, Accidental, Clef, Rest, Barline, TimeSig, /* … */ }

struct Candidate<T> { value: T, p: f32 }

struct Symbol {
    bbox: Rect,
    staff: usize,
    kind: Vec<Candidate<Glyph>>,          // classification candidates
    duration: Vec<Candidate<Duration>>,   // for notes/rests
    pitch_step: Option<i32>,              // half staff spacings relative to the middle line
}
```

## Milestones (proposal)

1. **Staves:** local detection, tracking, s(x), straightening. Debug output as an overlay image.
2. **Segmentation & noteheads:** remove lines, connected components, noteheads + pitch
3. **Single voice, single staff, printed:** stems, beams, flags, rests, barlines, then MusicXML
4. **Rhythm solver** with probabilities and measure sum
5. **WASM build** + small web demo (upload → overlay → Verovio rendering)
6. Extensions: chords, several voices, triplets, photos/rectification, app integration

## Tests

- **Synthetic test data with ground truth:** render MusicXML files with Verovio, export them as images and optionally distort them (rotation, perspective, curl, noise, blur). Compare the recognized result with the original MusicXML.
- Save debug overlays for each pipeline step (lines, bounding boxes, classes)
- Real scans of public domain sheet music (e.g. IMSLP) as a second test set

## Open questions

- Project name
- App platform and integration (Flutter + `flutter_rust_bridge`?)
- Target quality for phone photos: merely supported or a core use case?
- Repo structure (workspace with `omr-core`, `omr-wasm`, possibly `omr-cli` for tests)

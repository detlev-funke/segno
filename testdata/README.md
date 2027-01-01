# Test data

- `fixtures/`: synthetic pages from `tools/testdata/generate.mjs`.
- `private/<name>/`: real scans and photos. They live in the private repo `segno-testdata`, because sheet music
  editions may be copyrighted. With access, clone it next to this repo and link it:

```bash
ln -s ../../segno-testdata testdata/private
```

## Adding a real page

Put `page.jpg` and `truth.txt` into `private/<name>/`, then:

```bash
cd tools/testdata && npm install && node build-truth.mjs <name>
```

This checks measure sums, slurs and the number of syllables, and creates:

| File | Content |
|---|---|
| `truth.musicxml` | Ground truth as MusicXML |
| `positions.json` | Position of each notehead and barline on the photo |
| `review.html` | Review page: photo with overlay, re-engraving below, with playback |

`align.py` needs Python with numpy and Pillow.

Once a person has verified the page, copy `build/staves.json` next to `page.jpg`. From then on it is a reference
page in `cargo test`, and its lines stay fixed even if the detection changes. Until then, the page is a draft:
`cargo test --release --test symbols -- --ignored --nocapture drafts` compares it without failing.

## Reviewing all pages

`python3 tools/testdata/review-all.py` recognizes every page in the list `private/review/pages.json` and writes one file to
`target/review/`, in which all of them can be looked at, ticked and marked. `review-all.py accept <text>` takes over what the
reviewer has copied from it; ticked pages without marks are then left out as long as their result stays the same.

`review-all.py of <folder>` does the same for a collection of its own, listed in `private/<folder>/review/pages.json`. It has
its own numbers and ticks; `accept` finds the collection by the first line of the text.

## Format of `truth.txt`

```
key: -1                 key signature (negative = flats); `key: -1 first` if only the first line shows it
time: 2/2 cut           time signature, optional symbol
clefs: G F              clefs from top to bottom
system 435 715          new system, upper and lower edge in image pixels
turn: 1                 quarter turns clockwise until the photo is upright, before `system`
measure 5 partial       measure; options: partial, repeat-start, repeat-end, double, final, open
  R1: a3+f4/2u          voice: R = upper, L = lower staff, then the number
```

Note: `pitches/value`, e.g. `f4+a4/4.` (chord, dotted quarter), rest `r/4`, gap in a second voice without a printed rest `s/8`.
Followed by any of these, in any order:

| Mark | Meaning |
|---|---|
| `u` `d` | stem up / down |
| `~` | tie to the next note, also on single chord notes (`d4+g4~/4`) |
| `t` | one of three notes of a triplet |
| `(1` `)1` | slur 1 starts / ends; odd numbers above, even numbers below |
| `[` `]` | beam starts / ends |
| `^` | fermata |
| `!` | arpeggio through the whole chord |
| `*` | cue size |
| `&` | the head is printed to the right of the simultaneous head of the other voice |
| `<` `>` `\|` | crescendo hairpin, diminuendo hairpin, end of hairpin |
| `@mf` | dynamics |

Always write the sounding pitch (`bb4` = B♭, even in a flat key); `n` stands for a printed natural sign.
Handwritten additions do not belong in the ground truth.

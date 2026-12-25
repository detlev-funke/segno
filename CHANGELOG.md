# Changelog

## 0.1.0

First release. [Open segno](https://detlev-funke.github.io/segno/) in the browser: it reads scans, photos and PDF files of
sheet music on your own device and writes MusicXML.

- **Notes:** staves and systems, clefs, keys and time signatures, barlines, notes in up to two voices per staff, rests,
  accidentals, triplets and grace notes. The length of the measures is used to check and correct the note values.
- **Signs:** ties, slurs, hairpins, dynamics, articulations, fermatas, arpeggios, breath marks, octave lines, repeats with
  their endings, segno, coda, D.C. and D.S.
- **Words:** printed lyrics, chord symbols, tempo and expression, and metronome marks.
- **Pieces of several pages** become one score.
- **Corrections by hand** of every step, on the page and in the new engraving, with drag and drop and colors for the confidence.

Known limits: expect wrong letters in small or worn print. On pages written by hand, notes and slurs are read, but not lyrics,
chord symbols and grace notes. Trills and tremolos are not read yet.

The ZIP file contains the same page for your own web server, for example `python3 -m http.server`.

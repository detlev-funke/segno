# Changelog

## 0.4.0

- **Lyrics:** quotation marks and brackets around sung words, small apostrophes, words that two voices share between their
  lines, and hyphens that are missing in one voice but printed in the others. An "s" that looks different from the one of the
  font is no longer read as "c".
- **Signs:** dashed slurs that begin steeply or go on in the next line, and dynamics that touch a rest.
- **Notes:** in old prints, black heads that two voices share and short thick stems, and thin beams at the height of ledger
  lines.
- **Faster:** 11 to 18 percent less computing time for a page.

## 0.3.0

- **Printed words:** names of voices and players above the staves, such as "Solo.", "SOPRANOS and ALTOS" or "S. A. T. B.",
  words for the organ such as "both hands.", words in parentheses, and words that touch a slur or reach into the staff.
  Metronome marks are read in worse prints, too.
- **Lyrics:** more periods and commas, short hyphens of old prints, apostrophes in words like "O'er" and "wir's", and fewer
  letters mistaken for similar ones, as in "by", "un" and "In".
- **Signs:** ties that continue behind a jump, two curves between the same chords, dashed slurs around a staff line and over
  line breaks, accents far away from the staff, and sharps that looked like naturals.
- **Notes:** two voices that share a head with a flag, three voices with small notes, and clefs that cannot be read follow
  similar systems.

## 0.2.0

- **New signs:** trills, tremolos between two whole notes, and the dynamics sf, sfz and sffz. Trills and tremolos can also be
  set by hand, the latter at a single note as well.
- **Found more often:** dynamics in a book font, arpeggios with a straight line that swells, short slurs, ties cut off at the
  start or end of a line, and accents beside dynamics.
- **Lyrics:** more apostrophes and exclamation marks, and a more careful choice between similar fonts.
- **Faster:** about a fifth less computing time for a page, and about a third less after a correction by hand.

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

# Changelog

## 0.8.25

- **Half and whole notes:** Prints with rather small noteheads are no longer taken for handwriting, which lost their half notes and
  lyrics. Half notes in small scans are no longer filled and read as quarters, nor taken for cue notes, and those with narrow holes are
  found in chords, too. More whole notes are found, such as large ones on lines and those on short ledger lines, and two above each
  other are no longer read as one half note.
- **Notes:** Seconds that lean the other way in old prints, the middle one of three grace notes without its stem, and low heads on pale
  ledger lines are found more often. Chords in pale copies whose stem is broken between the heads are read completely. A flag is no
  longer taken for a flat or a second head. Reading no longer fails on notes at the edge of the picture.
- **Rhythm:** Gray half rests and those whose dot stands close to them are found. Stems that end at the inner one of two or three beams
  no longer hide the outer ones. A broken sharp of the key is no longer read as a rest. In worn copies, the two beams of sixteenths are
  kept apart, and pale eighth rests are found. Triplet brackets are found if their digit is not exactly in the middle, and if the stems
  of the notes change direction.
- **Chord symbols:** They are found between the voices and the piano and between the two staves of a piano, and also in soft, pale,
  dotted and italic print, with raised sharps and endings such as `sus9`, `m7(add4)` and `(no3rd)`. Measure numbers, accents and words no
  longer become chord symbols.
- **Lyrics:** They are found on pages with few words and many chord symbols or with a dot screen, where whole lines were missing. Short
  lines of two or three syllables and hummed "uh", "Ooh" and "Oo" are read, and so are lines that repeat a word, such as "fum, fum,
  fum!". Translations in italics are read more reliably, above all on poor pictures. Dots of a screen and dirt no longer become hyphens,
  and "e" and "o", "J" and "l", and a single "I" are told apart better in small or pale print.
- **Texts:** More words for the musicians are read, such as "unison", "melody", "Echo" and instructions for organ stops, and words
  crossed by a pencil line are found again. Accents in short names are read. Titles whose small letters were taken for larger ones are
  read better.
- **Barlines and systems:** Pale barlines are found if other staves of the system have them at the same place, and repeats are the same
  in all staves of a system. A voice and its piano stay together where the left edge of a copy is cut off or dark. First and second
  endings whose bracket reaches down to the staff are read.
- **Rehearsal marks:** Many more numbers and letters in frames are read, also in blurred prints, and large letters without a frame.
- **Keys and time signatures:** New time signatures are found on pages that begin without one. 4/4 in narrow bold digits is no longer
  read as 7/4 or as a barline. A change of key shows all its sharps or flats, and a measure number above the staff no longer adds a sharp.
- **Slurs and ties:** Dashed slurs drawn by hand are found, also in small pictures, and so are ties between repeated notes that stand
  very close together. Ties end at their notes and no longer run on along a staff line. The uneven edge of a staff line is no longer read
  as a slur, nor a slur at the last line of a small photo as a rest.
- **Staves:** No staves are found any more in the dark edge of a copy, and the ends of the staves of the next page are left out.

## 0.8.24

- **Slurs and ties:** They are drawn closer to the print: smooth along staff lines, up to their pale ends, and no longer on into the
  next one.
- **Dots:** Each of two voices that share a head has its own dot. Dots that touch a slur, large ones, and those above the next note of
  another voice are drawn where they are printed. Staccato dots that touch a pencil stroke are found.
- **Notes:** Where two voices touch, each head belongs to the right stem. Small notes that end a trill are read as grace notes, and the
  small head of a single chord as small. Fewer heads of chords are lost in blurred pictures.
- **Rests:** Notes in small photos are no longer read as eighth rests.
- **Signs:** Flats with a torn or short stroke are found in old and worn prints, and a worn comma is read as a breath mark. A dynamic
  mark that is cut off at the edge of the picture is completed from the other staves. "gliss." along its line is read.
- **Names of instruments:** Those with numbers, keys and plurals are read, such as "Violin 1" or "Horn 3 in F".
- **Texts:** Titles in geometric fonts, names with accents such as "č" and "ë", torn words, and words in another type within a line are
  read better. In scores of several pages, a footer that was misread on one page is corrected from the others.
- **Lyrics:** Closing quotation marks beside an exclamation mark are kept, and a line in brackets that ends with "!" is no longer lost.
- **Staves:** Tablatures and strumming patterns with six lines are no longer read as staves.

## 0.8.23

- **Names of voices and instruments:** What is printed in front of the first system, such as "S" above "A", "Soprano" or "Piano", is
  read, drawn in place, can be corrected, and names the parts in the MusicXML file. A name that is typed in goes first.
- **Texts:** Small footers, names and publisher lines are read more reliably, because each word is compared with all other readings of
  the line. Similar letters such as G and C, L and I, or rn and m are told apart better, and dots between words are found more often.
- **Lyrics:** The dark foot of a letter is no longer read as a period, a slanted exclamation mark no longer as a question mark, and an
  "e" whose upper half is closed no longer as a "c".
- **Numbers of verses:** They are also found on small photos.
- **Chords:** Brackets in front of chords are read and can be added, moved and deleted. Small heads in a chord with usual ones are read
  as small.
- **Dots:** The dots of notes and rests are drawn where they are printed, for example below the line for a lower voice.
- **Slurs and ties:** Those that end behind a staff line, and dashed ones, are drawn up to their ends.
- **Rests:** More eighth rests are found in worn copies, and whole rests above the staff in blurred scans. A dash above a staccato dot
  is no longer read as a rest.
- **Signs:** Two fingerings above each other are no longer read as a sharp.
- **Poor photos and worn copies:** More notes of chords, pale heads and tiny grace notes are found. Notes whose pale stem ends just
  before the beam keep it, and slurs or lines beside a beam no longer halve the values of the notes.

## 0.8.22

- **Numbers of verses:** "1.", "(2.)" or "1.–3." in front of the lyrics is read, shown at its place, written to the MusicXML file,
  and can be typed and corrected together with the syllable.
- **Texts:** Titles in capitals are read much better, and footers, order numbers and years in small print more reliably. "Hm" is read as
  a sung syllable, and a line that begins with "O" is no longer taken for a new verse.
- **Trills:** Wavy lines can be added, moved, stretched and deleted by hand. One that goes on from the page before is found without
  "tr".
- **Signs:** Octave lines, pedal brackets and trill lines go on over the end of a page. Accents across the outermost staff lines,
  staccato dots right beside an "f", a large "ff" with ink beside it, an "sf" with a torn "s", and worn or blurred sharps and naturals
  are read. Marks between two staves belong to the closer note.
- **Hairpins:** They reach to the end of their point.
- **Slurs and ties:** Two slurs in a row no longer meet at one note when the first ends at the note before. A slur that touches a
  hairpin is no longer read as two.
- **Fermatas:** Over or under two voices, they belong to the voice on their side.
- **Poor photos and worn copies:** Very pale stems are found by their whole length, ragged heads in chords are read, black heads in
  thirds that run into each other stand at the right height, and a slur along a beam is no second beam. The half note right below
  a black head is kept, and more blurred sharps are found.
- **Rests:** Letters of the lyrics and naturals in parentheses are no longer read as quarter rests.

## 0.8.21

- **Pale pages:** Photos and scans with weak contrast are read much better: thin stems and barlines no longer get lost.
- **Small photos:** Staff lines are no longer taken for beams, half notes of old prints keep their holes, and half rests beside
  blurred staff lines are found.
- **Notes:** Black notes of old prints are no longer read as quarter rests. Worn copies with a few small staves are read as well as
  others.
- **Signs:** Repeat signs are recognized even if their dots are pale or blurred, and a blurred time signature is no longer read
  as notes, neither at the beginning nor within a line. A second piece on the page no longer changes the time signature of the
  first. More accents above low notes and worn "f" are found.
- **Trills:** The wavy line behind a trill is read, drawn and written to the MusicXML file, also over several systems.
- **Hairpins:** A hairpin that goes on on the next page is a single one in the MusicXML file.
- **Fingerings:** A digit right behind a word such as "cresc." is read. Digits of larger numbers are no fingerings.
- **Slurs and ties:** Ledger lines that touch are no longer read as a tie, and slurs over two staves begin at the right note.
- **Texts:** "Sw." and other directions in the italics of old engravings are read, and a line with a colon, as in "Arr.: Name",
  stays in one piece. Fewer letters of names and notes are misread because of other misread words.
- **Lyrics:** Rare letters are told better from similar ones, as in "car" and "Ein".
- **Fixed:** Blurred pages with ties could stop the recognition.

## 0.8.20

- **Notes:** Chords of small and normal heads are no longer split into two voices, and small heads on ledger lines below others are
  read. A change of the clef within a line keeps the octave of its voice.
- **Signs:** Brackets for the pedal can be added, moved, changed and deleted by hand. The star that releases the pedal is no longer read
  as a coda sign, the dot of a slanted "i" no longer as staccato, and letters below the staff no longer as eighth rests. A pedal
  bracket that breaks off before "simile" is read.
- **Fingerings:** Pencil strokes and numbers in footnotes are no longer read as fingerings, and worn digits are found more often.
- **Slurs and ties:** They end before the stem or barline of their note, and short, steep slurs are followed up to their notes. Ties
  along a staff line are drawn up to their ends.
- **Lyrics:** The second line of lyrics between two staves goes to the lower one if it is sung there. Pale periods, commas close to the
  next word and the apostrophe before an "s" are no longer lost, and question marks with a broken hook, colons and semicolons close to
  their word are read. Lyrics that go on in a lower line are no second verse.
- **Texts:** Words close to a staff of a single line, like "Clap", are read even if a letter touches a rest. The end of a direction no
  longer appears a second time as text. Directions like "Gt." are kept above another line, and so are lines like "Repeat Verse 1
  D.S. (p. 73)" beside their jump.

## 0.8.19

- **Notes:** Tenor voices with a small 8 below the treble clef sound an octave lower, also in the MusicXML file. This clef can be
  chosen by hand, too.
- **Rhythm:** Small sixteenth notes above other voices are no longer read as triplets.
- **Slurs and ties:** They are drawn up to their ends, and no longer into the dots and ledger lines beside them. The bow of a
  letter is not taken for the beginning of a slur.
- **Texts:** Small and blurred names and words are read better, also "©". Two words that nearly touch are divided. Abbreviations
  like "SATB" are no longer replaced by words, and specks appear less often as text.

## 0.8.18

- **Clapping:** staves of a single line are read, with crossed notes, rests and barlines, also in systems of two measures. They are written
  to MusicXML with a percussion clef. The panel of a staff has a switch for five lines or one.
- **Notes:** in blurred scans and photos, sixteenths with two flags or a short steep beam are read more often. Blurred staff lines are no
  longer taken for a second beam, and flags no longer for small heads.
- **Signs:** naturals with a short right stroke are no longer missed.
- **Slurs and ties:** they are drawn to their ends, also where a staff line, a barline or a bend hides them, and no longer run into note
  heads or along lines.
- **Lyrics:** small, pale and thick hyphens are found, and in photos with bent lines they lie on the print.
- **Texts:** "j" and "i" are told apart, as in "Alleluja", and "ei" at the end of a syllable is no longer read as "e:". The coda sign is
  no longer read as letters. Titles and footers whose text was corrected keep the places of their words.

## 0.8.17

- **Notes:** in blurred scans, black heads that touch a line are no longer put one step too low, and merged flags are no second head.
  Stems no longer run into the lyrics or past their beam.
- **Signs:** flats right behind or above another head and pale sharps of small notes are found.
- **Rhythm:** a blurred staff line beside the end of a stem is no longer read as a flag, short measures keep notes with a clear flag as
  eighths, and a sixteenth right before a barline no longer turns it into a repeat.
- **Slurs and ties:** ties that a flag crosses, or whose ends have different heights, are drawn on their print. Thick slurs on a staff
  line are drawn in their middle, and curves no longer go on behind the end of their print. Slurs on the top or bottom line are also
  found in small pictures, and a slur between two staves is no longer read twice.
- **Lyrics:** hyphens are drawn where they are printed, also several of them in a wide gap.
- **Texts:** the words of titles, names and footers are drawn where they are printed, also in slanted lines. Fewer words in small print
  are misread.

## 0.8.16

- **Notes:** in small, poor images flags, the ends of short beams and the white between beams are no longer read as notes, and neither is
  the gap between a black note and its dot. Stems end before the text above or below them. Heads on ledger lines lie on the print, also
  beside a slur or with a short line, and a head on top of a ledger line between other notes has the right pitch.
- **Rhythm:** a dotted eighth with a sixteenth is recognized even if the dot is hidden.
- **Slurs and ties:** slurs over an accidental in parentheses are drawn from where they begin. Ties go on behind a barline that breaks
  them, and more ends of ties at the start of a line are found, also with two voices.
- **Lyrics:** an "l" that is printed clearly is no longer read as an "i" below a dot of the line above, and a short word is no longer
  replaced by the longer one of another verse.
- **Texts:** small print in coarse images, such as copyright lines, is read better.

## 0.8.15

- **Notes:** half notes in old prints are no longer read as small notes when their end looks like a small head, and all notes of a small
  voice keep their small size. Chords whose stem is broken at each head stay one chord. Heads on ledger lines are marked at the height of
  their printed line.
- **Signs:** the clef and the key signature are found when the staff lines are pale at the start of a staff.
- **Rhythm:** a single flag that crosses thick staff lines in a photo is no longer read as two flags.
- **Slurs and ties:** more of those that lie on a staff line are found. Slurs that cross a staff line or a sign are drawn over their whole
  length and without a step. A slur at a note that two voices share belongs to the voice on its side, and the short end of a tie after a
  line break is drawn more often.
- **Lyrics:** hyphens that touch the letters beside them divide syllables, and periods and commas behind lyrics are lost less often.
  Single words at the beginning or end of a verse are read. Two staves that share a line of lyrics both get their words, and repeated
  words in brackets are read even if one of them is blurred.
- **Texts:** names and abbreviations in capitals are read better in small print, and brackets around years more reliably. "•" between
  words and "..." behind them are read.

## 0.8.14

- **Notes:** black heads right above a short flag and the last head of a chord on ledger lines are read on the right step. Heads on
  short, pale or slightly shifted ledger lines are no longer missed, nor is a pale half note right below the black note of another
  voice. In the editor, heads are drawn exactly over the print.
- **Marks:** arpeggios are found in small photos.
- **Rhythm:** a voice of a piano that begins in the other staff starts on the right beat.
- **Slurs and ties:** they are drawn on their ink, also where a staff line hides them. Slurs in old prints end at their beam. Circles
  that someone drew around notes are no longer read as slurs, and the tip of a slur is no staccato dot.
- **Lyrics:** the lines that show how long a syllable is held are read, shown and written to MusicXML, and can be set by hand. Lyrics
  above the first staff are read. Syllables right below a stem, initials, and a period behind a held syllable are no longer lost. The
  staves of a choir also agree on hyphens after a misread word was corrected.
- **Texts:** titles in capitals, lines on curved paper and names in less common fonts are read better, and colons, periods and brackets
  are kept more often.
- **Fixed:** reading a page could stop with an error if a speck stood in front of the word "I". Lyrics that were removed by hand no longer
  come back as a wrong line of text when the page is opened again.

## 0.8.13

- **Notes:** more grace notes with a stroke are found before whole notes, and the end of a beam in a small photo is no longer taken for
  one. Ledger lines are drawn through the heads, also where handwriting does not put these exactly in their place.
- **Signs:** more blurred sharps are found, also before whole notes and below the staff. Blurred and small sharps, naturals and flats are
  told apart more reliably, and a blurred quarter rest is no longer taken for a sharp.
- **Rhythm:** blurred whole rests below the staff, triplets before two half notes in different voices, and a repeat right after a time
  signature.
- **Slurs and ties:** slurs of grace notes begin at the grace note. A tie of the upper of two voices that stand beside each other is no
  longer read as a slur.
- **Marks:** the brackets for the pedal and the word "ped." are read, shown and written to MusicXML. Dynamic marks are found right before
  a hairpin and before connected letters.
- **Lyrics:** syllables that are spoiled by a blot or a slur are read with the help of the other staves of a choir, the same words
  elsewhere on the page and the word they belong to. A word that is held over two notes is no longer divided between its letters.
- **Texts:** an H with a thin or broken middle in titles and names.

## 0.8.12

- **Notes:** half notes with a broken rim are read on the right line, whole notes right below a rest are found, and small chords below
  large notes are read more completely.
- **Rhythm:** notes under one beam stay in one voice when another voice joins in, so they no longer come half a beat late.
- **Slurs and ties:** they are found more often where a staff line, a stem or another curve touches them, over a line break, and in
  blurred photos. The end of a beam is no longer taken for part of a tie.
- **Marks:** pale staccato dots and those right behind a beam, and "p" and "pp" that touch a stem or an accent.
- **Hairpins:** they are found where a slur touches them and where one line fades away. In MusicXML, a hairpin that goes on in the next
  line is a single one, and each one stops before the next one starts at the same note.
- **Lyrics:** missing hyphens between the syllables of known words are added, also beside specks. Letters that are hard to tell apart
  are compared with those of certain words on the same page, and closed ones are told from open ones, as in "Gaily". "I’m", "bar’" and
  "X-mas" are read, and short lines behind a word are no longer taken for a period or a hyphen.
- **Texts:** titles in capitals and copyright lines no longer mix in less plausible words of another reading.

## 0.8.11

- **Rhythm:** measures with three voices, or with voices that pause without rests, get the right beginnings of their notes. The whole
  rest of a second voice lasts for the whole measure in MusicXML.
- **Notes:** chords of half notes, small chords and the flags of small notes are read more reliably in photos. Short second stems at a
  shared head, pale half notes with short stems, low notes on very short stems and ragged heads under a beam are found. Where two
  voices are a second apart, each note stays in its own voice. Pencil lines and flags beside slurs are no longer taken for stems.
- **Claps:** crosses are found with only two notes and without ledger lines.
- **Dots and rests:** second dots beside ledger lines, and whole rests that sit slightly high at their line. The dot of a half note is
  no longer taken for another head.
- **Slurs and ties:** slurs over notes of very different height, such as triplets in the bass, and from a grace note to a much higher
  note. More of them are joined over a line break, and they are complete where handwriting crosses them or a staff line hides an end.
  Ties of two voices on the same notes and beside notes of other voices. Letters and a clef within the line are no longer taken for
  slurs.
- **Marks:** accents that touch a stem or a tie, short crescendo hairpins, small "f" marks, dynamics that touch a beam, and "sf" with a
  damaged s if another staff has it as well. Trills are no longer read as "fp".
- **Endings:** first and second endings are found in photos where their line is oblique.
- **Lyrics:** apostrophes before a comma, words that are divided at two notes, small words beside small staves, and words behind a line
  that shows how long a syllable is held. "cresc." with dashes and "a tempo" under a slur are no longer taken for lyrics.
- **Texts:** titles, names and footers in bold or sans-serif type and in capitals are read better, and put together from the best words
  of several readings. Lines with numbers are no longer dropped.

## 0.8.10

- **Notes:** whole notes of a third voice right beside a black head, the lower of two heads that touch each other, and torn whole
  notes behind an accidental. A head keeps its size if a sign or a ledger line touches it, and if two voices share it.
- **Rhythm:** a voice that goes on in the other staff of a piano keeps its values.
- **Slurs and ties:** long ones between neighboring notes whose beginning is lost.
- **Dynamics:** "sf" with a pale or torn s.
- **Slurs:** arcs that just clear higher notes between their ends, also from the first note of a line, and long ones that begin
  in the lower staff of a piano and end in the upper one. Two voices with a common head have one tie each.
- **Pedal:** "Ped." and the star where it is released are read, also in their old form and where they touch a note, and written to
  MusicXML. In the app, they can be set, moved and deleted like dynamics.

## 0.8.9

- **Notes:** half notes right below a black head of the other voice, notes right behind a natural or a sharp, blurred small notes above
  the other voice, and heads whose ledger line is touched by handwriting or a sign. Whole notes behind grace notes are found.
- **Grace notes:** tiny ones right behind their accidental.
- **Values:** beams between the two staves of a piano part, and flags that lie on a staff line. Dust at a ledger line is no longer
  taken for a dot. Where two voices share their heads, both of them get their beam.
- **Marks:** trills with a wavy line, staccato dots right above a fingering, and "sf" and "fp" that touch a barline or a dot.
- **Slurs and ties:** what runs inside of a beam is none, and they no longer begin at the foot of a fingering. The lower tie of a
  chord belongs to its lower note.
- **Fingerings:** digits that are certain, although they look a little like another one.

## 0.8.8

- **Texts:** words that stand lower than the rest of their line, headings whose letters stand apart, and "J", "g" and "ß", which were
  taken for "l", "e" and "B". Single unclear syllables are ignored on pages where nobody sings.
- **Notes:** in blurred prints, a black head whose stem is lost up to the next line, and a head on a ledger line that looked like two.
  A head on a ledger line is no longer taken for "ff".
- **Values:** dots beside ledger lines that are printed far apart. A slur that begins at the tip of a stem is no longer taken for a
  flag, and a steep slur no longer for a dot. Triplets that are cut off by the edge of the page keep their values.
- **Rests:** a clear quarter rest is no longer taken for an arpeggio, and paler ones are found.

## 0.8.7

- **Notes:** a head whose stem is torn over a whole space is found through the beam at the other end of the stem, and a clear head
  right behind a blurred accidental is no longer dropped.
- **Rhythm:** a single head that seems to have another size than the rest of its chord no longer counts as a voice of its own.
- **Articulations:** small rests are no longer read as accents.

## 0.8.6

- **Rests:** quarter rests that stand at any height above the staff, for example above the small notes of another text, with their
  dots. What looks like a rest is compared with the most usual rest of the page instead of the clearest one, so that pale and
  blurred ones are found as well. Parts of clefs are no longer taken for small rests.

## 0.8.5

- **Notes:** in copies of copies, a chord of which one head is pale. Small chords whose last head touches a sign, small seconds whose
  heads touch, and small notes with a long stem right above the head of the main voice.
- **Grace notes:** also right above their slur, and beside a barline that made them look like a half note.
- **Rests:** pale places above or below the staff are no longer taken for small rests.

## 0.8.4

- **Notes:** small notes that stand between the stems of two voices, or right above the head of the main voice, and a head on a pale
  ledger line if there is another one on the next line further out. Several clear heads are no longer replaced by one small head.
- **Values:** the dots of small chords, of small notes far from the staff and of small rests. In the middle of a beamed group of the
  other voice, a note with a flag of its own keeps its value.
- **Rests:** small eighth rests above or below the staff are found at any height.
- **Trills:** also if a slur begins right beside the letters. A quarter rest above the staff is no longer taken for one.

## 0.8.3

- **Notes:** where two voices meet side by side on one straight stroke, the black note is also found if the half note is the clearer one.
- **Arpeggios:** a flag that hangs down beside its stem is no longer taken for one.
- **Dynamics:** an "fp" whose p touches the point of a hairpin, and marks in the middle of a wide gap between two staves.
- **Lyrics:** a capital that was taken for a similar one, such as the D of "Doo" for an O, is corrected in the whole text.

## 0.8.2

- **Barlines:** the stem of a half note with a thin rim is no longer taken for one if it is as long as the staff is high.
- **Notes:** a second whose head on the other side of the stem is printed a little pale is found, and a head that belongs to the lower
  voice is no longer given to the upper one as well.
- **Chord symbols:** suspensions with a dash, such as E4–3 and D9–8. They can be typed with a hyphen.

## 0.8.1

- **Notes:** the small heads of a second voice are also found if they are smaller than usual, or a little beside their place below
  the staff.
- **Signs:** the small sharp or flat of a second voice is also found if the sign of the other voice stands between it and its note, and
  a small note with a flag is no longer taken for a sharp.
- **Worn copies:** sharps and naturals stay readable where the pores in the ink are filled, and with them the changes of the key at
  the end of a line. Two half notes whose rims touch are no longer taken for a black one.
- **Dynamics:** a p is also read if a slur begins right behind it.
- **Chord symbols:** E, B and F are told apart by their bars and bowls, also in fonts with large serifs.
- **Lyrics:** where a translation in italics stands below the words, each of the two is read with letters of its own. An "!" at the
  end of such a word is no longer taken for an l.
- **Texts:** a name below "Music by" or beside "Arr." belongs to it and is no title, and neither are words at the right edge.

## 0.8.0

- **Text around the staves:** the title, subtitle, names of those who wrote the music and the words, further verses, copyright notices
  and other lines are read, shown in their places and written to the MusicXML. They follow a few seconds after the notes. Each line can
  be changed, moved, added or deleted, and it can be chosen what it is, for example the title or a verse.
- **Drawing:** beams are straight, and two groups of notes above one another keep their own beams.
- **Dynamics:** "sf" with narrow letters, and an "f" or "p" that reaches into the staff.
- **Slurs** that end at a note of the staff below, also from the line before.
- **Endings:** digits in old bold fonts, and those that touch their bracket.
- **Systems** with fewer staves than the others on the page.
- **For other websites:** each page has the lists `texts` and `titles`. `recognize(files, { texts: false })` leaves them out.

## 0.7.1

- **Notes:** repeated chords are no longer taken for rests, and chords right behind several accidentals, half notes with a short stem
  beside a black note, whole notes with torn rims, heads with broken stems and pairs of tiny grace notes are found.
- **Signs:** double sharps and double flats, stairs of accidentals before a chord, the low sharps of tiny notes, "fp", rehearsal
  letters in circles, and more dots and rests in small staves. A clef or barline that is hard to read is compared with the other staves.
- **Triplets:** the beat on which the beams begin decides between possible triplets.
- **Slurs:** more thin ties between ledger lines.
- **Lyrics:** the text of a second song on the page is read in its own font.

## 0.7.0

- **Photos:** the pages are found, cut out of the full photo and straightened, and a photo of a double page becomes two pages.
  With *Crop the page*, the corners can be moved by hand, also with a finger.
  Large photos are made smaller without broken lines, so that more notes are found.
- **Worn copies:** heads and beams with holes or pale spots in them are found.
- **Staves of two sizes:** both are read on one page, as in chamber music with piano.
- **Fingerings:** the digits 1 to 5 at the notes are read, can be moved, changed and added by hand, and are part of the MusicXML.
- **Notes:** voices that join in only for single notes, two voices with their stems on the same side, whole groups with a beam on a
  staff line, whole notes that are open at a staff line, and dots further away from their note.
- **Signs:** changes to and from a C clef within a line, barlines right in front of an accidental, and sixteenth rests with small
  hooks.
- **Lyrics:** more syllables of sharp photos.
- **For other websites:** `recognize(files, { crop: false })` and the attribute `no-crop` turn the search for pages off. Each page
  says how large it is and where it is on its image.
- **Command line:** large images are made smaller like in the app, and pages are cut out unless `--whole` is given.

## 0.6.0

- **License:** segno is free to use, change and share under the MIT license.
- **For other websites:** a [guide for coding agents](https://github.com/detlev-funke/segno/blob/main/docs/HOWTO-AGENTS.md) with tested
  examples, also for React, for many files at once and without a website. Webpack is supported. If a part of the library cannot be
  loaded, there is an error instead of endless waiting.
- **Lyrics:** lines that change their height within a system, and words without a space between them.
- **Notes:** the right pitch on ledger lines that are printed too far from the staff.
- **Signs:** marks between the two staves of a piano belong to the upper one, hairpins begin and end with the right notes,
  slightly thicker barlines are not final ones, and more short arpeggios, blurred "cresc." and rehearsal marks are found.
- **Editor:** beams stay straight when one of their notes is moved far up or down.

## 0.5.0

- **New notes on the original:** the new notes are drawn exactly in the place of the printed ones. The original can be faded or
  hidden, and everything can be corrected in this view, too. A new layout is still there as a view of its own.
- **For other websites:** segno is now a library, see [docs/EMBEDDING.md](https://github.com/detlev-funke/segno/blob/main/docs/EMBEDDING.md).
  `recognize` answers MusicXML, `edit` lets the user correct the notes in a dialog first, and `<segno-editor>` is the whole editor
  as an element. [Three examples](https://detlev-funke.github.io/segno/embedding.html) show them.
- **Rehearsal marks:** numbers and letters in a frame are read, and can be set and changed by hand.
- **Sharp photos:** flags and dots of notes that two voices share, hairpins at an angle, dynamics in front of words, arpeggios with
  a thin line, and German instructions for choirs such as "Einige" and "Alle".
- **Prints:** G7 is no longer read as C7, half rests on thick staff lines, and all ties of a chord that go on in the next line.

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

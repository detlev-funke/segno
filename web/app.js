// The app: the editor on a page of its own, with example pages.
import './segno.js';

const EXAMPLES = [
  ['rhythm-photo.jpg', 'Rhythms, simulated phone photo'],
  ['melody.png', 'Melody'],
  ['rhythm.png', 'Rhythms with rests'],
  ['lyrics.png', 'Song with lyrics'],
  ['songsheet.png', 'Song sheet with title and verses'],
  ['chords.png', 'Song with chord symbols'],
  ['piano.png', 'Piano with chords'],
  ['ledger.png', 'Many ledger lines'],
  ['trio.png', 'Trio with three clefs'],
  ['slurs.png', 'Piano with ties and slurs'],
  ['graces.png', 'Piano with grace notes'],
  ['marks.png', 'Piano with articulations'],
  ['fingers.png', 'Piano with fingerings'],
  ['ornaments.png', 'Piano with arpeggios and octave lines'],
  ['sonata.png', 'Violin and piano with staves of two sizes'],
  ['duet-1.png duet-2.png', 'Two pages with repeats'],
];

const editor = document.querySelector('segno-editor');
const list = document.getElementById('example');
const own = new Option('Your page', '');
own.hidden = true;
list.append(own, ...EXAMPLES.map(([files, label]) => new Option(`Example: ${label}`, files)));

/** An example is being opened, not a file of the user. */
let chosen = false;
/** Opens the example that is chosen in the list; its pages are separated by spaces. */
function example() {
  const files = list.value.split(' ');
  chosen = true;
  editor.open(
    files.map((file) => new URL(`examples/${file}`, location.href)),
    { name: files[0].replace(/(-1)?\.\w+$/, '') },
  );
  chosen = false;
}
editor.addEventListener('segno-open', () => {
  if (!chosen) list.value = '';
});
list.addEventListener('change', example);
list.value = EXAMPLES[0][0];
example();

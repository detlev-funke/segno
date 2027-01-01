// Draws the letters of some free book fonts (SIL Open Font License) as small gray images for the recognition of lyrics
// and chord symbols.
// Usage: node letters.mjs   (writes letters.bin, mark_letters.bin, prose_letters.bin, accent_letters.bin, title_letters.bin and
// chord_letters.bin in crates/omr-core/src)
//
// Format: x-height in pixels and number of fonts, one byte each. Then for each letter: font, height of the top edge
// above the baseline (signed), width, height, code point (2 bytes, little endian) and the pixels from top left to bottom
// right with 4 bits each, 0 = paper, 15 = ink, the first one in the lower half of a byte.
//
// The licence of the fonts applies to all six files as well, see letters.LICENSE next to them. The fonts are only needed to
// write them again: npm install --no-save $(node letters.mjs --fonts)
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Resvg } from '@resvg/resvg-js';

const HERE = dirname(fileURLToPath(import.meta.url));
const X_HEIGHT = 12;
/** Folder, file and family of each font. */
const FONTS = [
  ['old-standard-tt', '400Regular/OldStandardTT_400Regular', 'Old Standard TT'],
  ['old-standard-tt', '700Bold/OldStandardTT_700Bold', 'Old Standard TT'],
  ['tinos', '400Regular/Tinos_400Regular', 'Tinos'],
  ['tinos', '400Regular_Italic/Tinos_400Regular_Italic', 'Tinos'],
  ['arimo', '400Regular/Arimo_400Regular', 'Arimo'],
  ['gelasio', '400Regular/Gelasio_400Regular', 'Gelasio'],
  ['eb-garamond', '400Regular/EBGaramond_400Regular', 'EB Garamond'],
  ['libre-baskerville', '400Regular/LibreBaskerville_400Regular', 'Libre Baskerville'],
];
/** More for texts that are not sung, where the page has more kinds of type */
const PROSE_FONTS = [
  ['lato', '400Regular/Lato_400Regular', 'Lato'],
  ['libre-baskerville', '400Regular_Italic/LibreBaskerville_400Regular_Italic', 'Libre Baskerville'],
  ['arimo', '700Bold/Arimo_700Bold', 'Arimo'],
  ['libre-baskerville', '700Bold/LibreBaskerville_700Bold', 'Libre Baskerville'],
  ['old-standard-tt', '400Regular_Italic/OldStandardTT_400Regular_Italic', 'Old Standard TT'],
];
/** Only for titles: with an "a" that is a circle and a stroke */
const TITLE_FONTS = [['jost', '400Regular/Jost_400Regular', 'Jost']];
const CIRCLES = { Jost: [['league-spartan', '400Regular/LeagueSpartan_400Regular', 'League Spartan'], /[aäà]/] };
const CHORD_FONTS = [
  ['tinos', '400Regular/Tinos_400Regular', 'Tinos'],
  ['tinos', '700Bold/Tinos_700Bold', 'Tinos'],
  ['arimo', '400Regular/Arimo_400Regular', 'Arimo'],
  ['arimo', '700Bold/Arimo_700Bold', 'Arimo'],
  ['arimo', '700Bold_Italic/Arimo_700Bold_Italic', 'Arimo'],
  ['gelasio', '400Regular/Gelasio_400Regular', 'Gelasio'],
  ['eb-garamond', '400Regular/EBGaramond_400Regular', 'EB Garamond'],
];
const LETTERS = 'abcdefghijklmnopqrstuvwxyzäöüßABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÜéèàçñ0123456789.,;:!?’()„“”';
/** Only in texts that are not sung */
const MARKS = '–-&/©+*';
/** Small letters of other languages, in names and titles */
const ACCENTS = 'ëêâáåæîïíôóòøœûúùčćšžřěńőłý';
/** Lato has not all of them. */
const ACCENTS_OF_OTHERS = { Lato: [FONTS[4], /[čřěő]/] };
/** Sharps and flats come from the music font, see glyphs.mjs. */
const CHORD_LETTERS = 'ABCDEFGHabcdefghijmsuM0123456789()/#+°ø';

if (process.argv.includes('--fonts')) {
  console.log([...new Set([...FONTS, ...PROSE_FONTS, ...TITLE_FONTS, CIRCLES.Jost[0], ...CHORD_FONTS].map(([dir]) => `@expo-google-fonts/${dir}`))].join(' '));
  process.exit();
}

const FINE = 4; // subpixels per pixel
const SIZE = 80 * FINE;
/** Coverage of a letter in fine pixels; the baseline is at 50 * FINE, the origin at 20 * FINE. */
function draw([dir, file, family], letter, fontSize) {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${SIZE}" height="${SIZE}"><text x="${20 * FINE}" y="${50 * FINE}" font-family="${family}" font-weight="${file.includes('700') ? 700 : 400}" font-style="${file.includes('Italic') ? 'italic' : 'normal'}" font-size="${fontSize}">${letter.replace('&', '&amp;')}</text></svg>`;
  const font = { fontFiles: [join(HERE, `node_modules/@expo-google-fonts/${dir}/${file}.ttf`)], loadSystemFonts: false };
  const { pixels } = new Resvg(svg, { background: 'white', font }).render();
  const at = (x, y) => 1 - pixels[4 * (y * SIZE + x)] / 255;
  let [x0, x1, y0, y1] = [SIZE, -1, SIZE, -1];
  for (let y = 0; y < SIZE; y++) for (let x = 0; x < SIZE; x++) if (at(x, y) > 0.5) [x0, x1, y0, y1] = [Math.min(x0, x), Math.max(x1, x), Math.min(y0, y), Math.max(y1, y)];
  if (x1 < 0) throw new Error(`${family} has no ${letter}`);
  return { at, x0, x1: x1 + 1, y0, y1: y1 + 1 };
}

/** `others`: for a family, another font and the letters that come from it; `first`: number of the first font */
function write(name, fonts, letters, others = {}, first = 0) {
  const out = [X_HEIGHT, first + fonts.length];
  fonts.forEach((font, i) => {
    const index = first + i;
    const x = draw(font, 'x', 100);
    const size = (100 * X_HEIGHT * FINE) / (50 * FINE - x.y0);
    const height = (font, letter) => 50 * FINE - draw(font, letter, size).y0;
    for (const letter of letters) {
      const [another, which] = others[font[2]] ?? [];
      const other = which?.test(letter) && another;
      // Figures from another font are as high as the capital letters, and its small letters as high as the own ones.
      const [like, its] = /\d/.test(letter) ? ['E', '7'] : ['x', 'x'];
      const own = other ? (size * height(font, like)) / height(other, its) : size;
      const { at, x0, x1, y0, y1 } = draw(other || font, letter, own);
      // The left edge of the ink is at a pixel edge, so that the letters line up.
      const [top, bottom] = [Math.floor(y0 / FINE), Math.ceil(y1 / FINE)];
      const width = Math.ceil((x1 - x0) / FINE);
      out.push(index, (50 - top) & 255, width, bottom - top);
      const code = letter.codePointAt(0);
      out.push(code & 255, code >> 8);
      const pixels = [];
      for (let row = top; row < bottom; row++) {
        for (let column = 0; column < width; column++) {
          let sum = 0;
          for (let y = 0; y < FINE; y++) for (let k = 0; k < FINE; k++) sum += at(x0 + column * FINE + k, row * FINE + y);
          pixels.push(Math.round((15 * sum) / FINE ** 2));
        }
      }
      if (pixels.length % 2) pixels.push(0);
      for (let i = 0; i < pixels.length; i += 2) out.push(pixels[i] | (pixels[i + 1] << 4));
    }
  });
  writeFileSync(join(HERE, '../../crates/omr-core/src', name), Uint8Array.from(out));
  console.log(`${name}: ${fonts.length * [...letters].length} letters, ${out.length} bytes`);
}

write('letters.bin', FONTS, LETTERS);
write('mark_letters.bin', FONTS, MARKS);
write('prose_letters.bin', PROSE_FONTS, LETTERS + MARKS, {}, FONTS.length);
write('accent_letters.bin', [...FONTS, ...PROSE_FONTS], ACCENTS, ACCENTS_OF_OTHERS);
write('title_letters.bin', TITLE_FONTS, LETTERS + MARKS + '#', CIRCLES, FONTS.length + PROSE_FONTS.length - 1);
// The figures of Gelasio reach above and below the others, which is unusual for chord symbols.
write('chord_letters.bin', CHORD_FONTS, CHORD_LETTERS, { Gelasio: [CHORD_FONTS[0], /\d/] });

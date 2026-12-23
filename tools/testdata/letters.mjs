// Draws the letters of some free book fonts (SIL Open Font License) as small gray images for the recognition of lyrics.
// Usage: node letters.mjs   (writes crates/omr-core/src/letters.bin)
//
// Format: x-height in pixels and number of fonts, one byte each. Then for each letter: font, height of the top edge
// above the baseline (signed), width, height, code point (2 bytes, little endian) and the pixels from top left to bottom
// right with 4 bits each, 0 = paper, 15 = ink, the first one in the lower half of a byte.
//
// The licence of the fonts applies to letters.bin as well, see letters.LICENSE next to it. The fonts are only needed to
// write the file again: npm install --no-save $(node letters.mjs --fonts)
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
const LETTERS = 'abcdefghijklmnopqrstuvwxyzäöüßABCDEFGHIJKLMNOPQRSTUVWXYZÄÖÜéèàçñ0123456789.,;:!?’()„“”';

if (process.argv.includes('--fonts')) {
  console.log([...new Set(FONTS.map(([dir]) => `@expo-google-fonts/${dir}`))].join(' '));
  process.exit();
}

const FINE = 4; // subpixels per pixel
const SIZE = 80 * FINE;
/** Coverage of a letter in fine pixels; the baseline is at 50 * FINE, the origin at 20 * FINE. */
function draw([dir, file, family], letter, fontSize) {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${SIZE}" height="${SIZE}"><text x="${20 * FINE}" y="${50 * FINE}" font-family="${family}" font-weight="${file.includes('700') ? 700 : 400}" font-style="${file.includes('Italic') ? 'italic' : 'normal'}" font-size="${fontSize}">${letter}</text></svg>`;
  const font = { fontFiles: [join(HERE, `node_modules/@expo-google-fonts/${dir}/${file}.ttf`)], loadSystemFonts: false };
  const { pixels } = new Resvg(svg, { background: 'white', font }).render();
  const at = (x, y) => 1 - pixels[4 * (y * SIZE + x)] / 255;
  let [x0, x1, y0, y1] = [SIZE, -1, SIZE, -1];
  for (let y = 0; y < SIZE; y++) for (let x = 0; x < SIZE; x++) if (at(x, y) > 0.5) [x0, x1, y0, y1] = [Math.min(x0, x), Math.max(x1, x), Math.min(y0, y), Math.max(y1, y)];
  if (x1 < 0) throw new Error(`${family} has no ${letter}`);
  return { at, x0, x1: x1 + 1, y0, y1: y1 + 1 };
}

const out = [X_HEIGHT, FONTS.length];
FONTS.forEach((font, index) => {
  const x = draw(font, 'x', 100);
  const size = (100 * X_HEIGHT * FINE) / (50 * FINE - x.y0);
  for (const letter of LETTERS) {
    const { at, x0, x1, y0, y1 } = draw(font, letter, size);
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
writeFileSync(join(HERE, '../../crates/omr-core/src/letters.bin'), Uint8Array.from(out));
console.log(`${FONTS.length * LETTERS.length} letters, ${out.length} bytes`);

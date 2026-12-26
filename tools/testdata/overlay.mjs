// Review page with the recognized notation on top of the original pages.
// Usage: node overlay.mjs <out.html> <title> <image>...
// Needs `<image>.json` and `<image>.upright.jpg`, see crates/omr-wasm/examples/page_json.rs.
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { notation } from '../../web/notation.js';

const esc = (s) => String(s).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('"', '&quot;');
const [out, title, ...images] = process.argv.slice(2);
const css = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'overlay.css'), 'utf8');
const script = readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'overlay-page.js'), 'utf8');

function size(jpeg) {
  for (let i = 2; i < jpeg.length; i += 2 + jpeg.readUInt16BE(i + 2)) {
    if (jpeg[i + 1] >= 0xc0 && jpeg[i + 1] <= 0xc3) return [jpeg.readUInt16BE(i + 7), jpeg.readUInt16BE(i + 5)];
  }
  throw new Error('Not a JPEG');
}

const pages = images.map((path, i) => {
  const page = JSON.parse(readFileSync(`${path}.json`, 'utf8'));
  const jpeg = readFileSync(`${path}.upright.jpg`);
  const [width, height] = size(jpeg);
  const off = page.measures.length;
  const facts = page.staves.length
    ? `${page.notes.length} notes on ${page.staves.length} staves${off ? `, ${off} ${off === 1 ? 'measure does' : 'measures do'} not add up` : ''}`
    : 'No staves found';
  return `<section data-page="${i + 1}"><h2>Page ${i + 1}<span>${facts}</span></h2>
<div class="page"><img src="data:image/jpeg;base64,${jpeg.toString('base64')}" width="${width}" height="${height}" alt="Page ${i + 1}">
<svg viewBox="0 0 ${width} ${height}" aria-hidden="true">${notation(page)}<g class="marks"></g></svg></div></section>`;
});
const LAYERS = [['notes', 'Notes'], ['rests', 'Rests'], ['accidentals', 'Accidentals'], ['curves', 'Ties and slurs'], ['barlines', 'Barlines'], ['signatures', 'Clefs, keys and time'], ['dynamics', 'Dynamics'], ['directions', 'Tempo and expression'], ['articulations', 'Articulations and fermatas'], ['fingerings', 'Fingerings'], ['hairpins', 'Crescendo and diminuendo'], ['octaves', 'Octave lines'], ['repeats', 'Endings, segno and coda'], ['chords', 'Chord symbols'], ['lyrics', 'Lyrics'], ['measures', 'Measures that do not add up'], ['staves', 'Staves']];
writeFileSync(
  out,
  `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${esc(title)}</title><style>${css}</style></head><body>
<header><h1>${esc(title)}</h1>
<label>Print <input id="paper" type="range" min="0" max="100" value="55"></label>
<label>Recognized <input id="ink" type="range" min="0" max="100" value="80"></label>
<label>Size <input id="zoom" type="range" min="40" max="300" value="100"></label>
<button type="button" id="flip" aria-pressed="false">Original only</button>
<details><summary>Layers</summary><div>${LAYERS.map(([k, t]) => `<label><input type="checkbox" value="${k}"${k === 'staves' ? '' : ' checked'}><i class="${k}"></i>${t}</label>`).join('')}</div></details>
</header>
<p class="help">Everything in color was recognized. Click or tap a mistake to mark it, and the mark to remove it.</p>
<main>${pages.join('\n')}</main>
<aside id="found" aria-label="Marks" hidden><strong id="number"></strong><textarea id="text" readonly rows="3" aria-label="Places of the marks"></textarea>
<div><button type="button" id="copy">Copy</button><button type="button" id="share" hidden>Share</button><button type="button" id="clear">Remove all</button></div><p id="done" role="status"></p></aside><script>${script}</script></body></html>`,
);
console.log(`${out}: ${pages.length} pages`);

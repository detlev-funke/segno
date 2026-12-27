// Draws the letters of dynamics, accidentals, rests, clefs, time signatures, pedal marks and signs for jumps from the music font Leipzig (SIL Open Font License) as bitmaps for the recognition.
// Usage: node glyphs.mjs   (writes crates/omr-core/src/glyphs.rs)
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Resvg } from '@resvg/resvg-js';
import createVerovioModule from 'verovio/wasm';
import { VerovioToolkit } from 'verovio/esm';

const PER_SPACE = 10; // pixels per staff spacing
const FINE = 20; // for accidentals and rests with their thin strokes
const UNITS = 250; // font units per staff spacing
const ACCIDENTALS = { FLAT: ['E260', 'f'], NATURAL: ['E261', 'n'], SHARP: ['E262', 's'] };
const RESTS = { REST_WHOLE: ['E4E3', 1], REST_HALF: ['E4E4', 2], REST_QUARTER: ['E4E5', 4], REST_EIGHTH: ['E4E6', 8], REST_16TH: ['E4E7', 16] };
const CLEFS = { CLEF_G: ['E050', 'G', 2], CLEF_F: ['E062', 'F', 4], CLEF_C: ['E05C', 'C', 3] };
const JUMPS = { SEGNO: ['E047', 'segno'], CODA: ['E048', 'coda'] };
const METERS = { COMMON: ['E08A', 'common'], CUT: ['E08B', 'cut'] };
// Shapes of old prints, drawn here because the font does not have them.
const stem = (from, to) => `<path d="M0 ${from}V${to}" stroke="#000" stroke-width=".17"/>`;
const knob = (side, y) => `<circle cx="${side * 0.85}" cy="${y}" r=".25"/><path d="M${side * 0.85} ${y + 0.12}H0" stroke="#000" stroke-width=".2"/>`;
const OLD_RESTS = {
  OLD_REST_QUARTER: [4, stem(-1, 1) + knob(1, -0.45)],
  OLD_REST_EIGHTH: [8, stem(-1, 1) + knob(-1, -0.45)],
  OLD_REST_16TH: [16, stem(-1, 2) + knob(-1, -0.45) + knob(-1, 0.55)],
};
const OLD_CLEF_F = `<circle cy=".05" r=".35"/><g fill="none" stroke="#000" stroke-width=".15"><path d="M-.35 .05C-.5 -.35 0 -.6 .35 -.35"/><circle cy=".2" r=".78"/>
<path d="M.78 .1C.7 -1.35 -1.45 -1.35 -1.45 .4C-1.45 1.2 -.7 1.75 .15 1.75C.9 1.75 1.35 1.45 1.65 1.05"/></g>
<path d="M-1.4 .7C-1 2.1 .9 2.2 1.65 1.05C.9 1.8 -.6 1.7 -1.4 .7Z"/><circle cx="1.42" cy="-.48" r=".18"/><circle cx="1.42" cy=".5" r=".18"/>`;
const OLD_SEGNO = `<g fill="none" stroke="black"><path stroke-width=".13" d="M.95.32C.75 0 .06-.02.06.75C.06 1.3.8 1.3 1.4 1.44C2 1.56 2.55 1.7 2.55 2.2C2.55 2.9 1.85 2.95 1.65 2.52M1.93.04L.77 2.84"/><path stroke-width=".32" d="M.3 1.15C.8 1.5 1.9 1.35 2.35 1.78"/></g><circle cx=".89" cy=".57" r=".28"/><circle cx="1.75" cy="2.28" r=".28"/><circle cx="2.33" cy=".82" r=".26"/><circle cx=".38" cy="2.04" r=".26"/>`;
const OLD_PEDAL = `<g transform="scale(.0175)" fill="none" stroke="#000" stroke-width="12"><path d="M148 212C146 250 108 250 106 210C108 170 145 154 180 154C222 154 242 182 234 214C214 224 204 208 206 186M192 262C202 290 194 306 178 318C166 326 156 332 146 340M178 318C196 320 208 332 226 334"/>
<path stroke-width="22" d="M180 160C162 200 180 222 194 262"/><path d="M254 292C280 286 294 266 284 250C268 238 250 268 252 296C254 326 276 332 292 318M244 224C280 200 320 200 340 224"/><path stroke-width="16" d="M336 222C372 252 376 326 344 328C312 322 312 262 346 250"/></g><circle cx="6.79" cy="5.64" r=".2"/>`;
const LETTERS = { P: ['E520', 'p'], M: ['E521', 'm'], F: ['E522', 'f'] };
const TRILL = 'E566';
const PEDALS = { PEDAL: ['E650', 'Pedal down'], RELEASE: ['E655', 'Pedal up'] };
// Many prints have the marks in an italic book font: text, font, weight, size in staff spacings. The fonts have the SIL Open Font
// License as well, see letters.mjs.
const TEXT_LETTERS = {
  TEXT_F: ['f', 'eb-garamond', 'EB Garamond', '600SemiBold', 1.88],
  TEXT_FF: ['\ufb00', 'libre-caslon-text', 'Libre Caslon Text', '400Regular', 1.95],
  TEXT_S: ['s', 'libre-baskerville', 'Libre Baskerville', '600SemiBold', 1.9],
  TEXT_Z: ['z', 'eb-garamond', 'EB Garamond', '600SemiBold', 2.35],
};

const tk = new VerovioToolkit(await createVerovioModule());

/** Outline of a SMuFL glyph, taken from a score that contains it. */
function outline(code, { letter = 'p', accid, rest, clef = ['G', 2], meter = '', mark = 'segno' } = {}) {
  const mei = `<mei xmlns="http://www.music-encoding.org/ns/mei" meiversion="5.0"><music><body><mdiv><score><scoreDef ${meter}><staffGrp>
<staffDef n="1" lines="5" clef.shape="${clef[0]}" clef.line="${clef[1]}"/></staffGrp></scoreDef><section><measure><staff n="1"><layer n="1">${rest ? `<rest dur="${rest}"/>` : ''}<note dur="1" oct="4" pname="b"${accid ? ` accid="${accid}"` : ''}/></layer></staff>
<dynam staff="1" tstamp="1">${letter}</dynam><trill staff="1" tstamp="1"/><pedal staff="1" tstamp="1" dir="down" form="pedstar"/><pedal staff="1" tstamp="3" dir="up" form="pedstar"/><repeatMark staff="1" tstamp="1" func="${mark}"/></measure></section></score></mdiv></body></music></mei>`;
  if (!tk.loadData(mei)) throw new Error('Verovio could not load the glyph');
  const path = new RegExp(`id="${code}[^"]*"[^>]* d="([^"]+)"`).exec(tk.renderToSVG(1));
  if (!path) throw new Error(`Glyph ${code} not found`);
  return path[1];
}

/** `d`: outline from the font. `drawn`: SVG in staff spacings instead, with y pointing down. */
function bitmap(d, perSpace, drawn, fontFiles = []) {
  const k = perSpace / UNITS;
  const size = 16 * perSpace;
  const shape = drawn ? `<g transform="translate(${size / 2} ${size / 2}) scale(${perSpace})">${drawn}</g>` : `<path transform="translate(${size / 2} ${size / 2}) scale(${k} ${-k})" d="${d}"/>`;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}">${shape}</svg>`;
  const { pixels } = new Resvg(svg, { background: 'white', font: { fontFiles, loadSystemFonts: false } }).render();
  const rows = Array.from({ length: size }, (_, y) => Array.from({ length: size }, (_, x) => (pixels[4 * (y * size + x)] < 128 ? '#' : '.')).join(''));
  const used = rows.map((r, y) => (r.includes('#') ? y : -1)).filter((y) => y >= 0);
  const cut = rows.slice(used[0], used.at(-1) + 1);
  const x0 = Math.min(...cut.map((r) => (r.includes('#') ? r.indexOf('#') : size)));
  const x1 = Math.max(...cut.map((r) => r.lastIndexOf('#')));
  return { rows: cut.map((r) => r.slice(x0, x1 + 1)), origin: size / 2 - used[0] };
}

let out = `//! Shapes of dynamics, accidentals, rests, clefs, time signatures, pedal marks and signs for jumps, from the music font Leipzig, and a few letters
//! from book fonts (SIL Open Font License).
//! Generated by \`tools/testdata/glyphs.mjs\`; do not edit.

/// Pixels per staff spacing, for letters and for the other symbols.
pub const PER_SPACE: f32 = ${PER_SPACE}.0;
pub const PER_SPACE_FINE: f32 = ${FINE}.0;
`;
for (const [name, [code, letter]] of Object.entries(LETTERS)) {
  const { rows } = bitmap(outline(code, { letter }), PER_SPACE);
  out += `\n/// Letter "${letter}".\npub const ${name}: [&str; ${rows.length}] = [\n${rows.map((r) => `    "${r}",`).join('\n')}\n];\n`;
}
{
  const { rows } = bitmap(outline(TRILL), PER_SPACE);
  out += `\n/// Letters of a trill.\npub const TRILL: [&str; ${rows.length}] = [\n${rows.map((r) => `    "${r}",`).join('\n')}\n];\n`;
}
for (const [name, [text, folder, family, weight, size]] of Object.entries(TEXT_LETTERS)) {
  const file = join(dirname(fileURLToPath(import.meta.url)), `node_modules/@expo-google-fonts/${folder}/${weight}_Italic/${family.replaceAll(' ', '')}_${weight}_Italic.ttf`);
  const drawn = `<text font-family="${family}" font-style="italic" font-weight="${parseInt(weight, 10)}" font-size="${size}" stroke="#000" stroke-width=".05">${text}</text>`;
  const { rows } = bitmap('', PER_SPACE, drawn, [file]);
  out += `\n/// "${text}" in ${family}.\npub const ${name}: [&str; ${rows.length}] = [\n${rows.map((r) => `    "${r}",`).join('\n')}\n];\n`;
}
for (const [name, [code, accid]] of Object.entries(ACCIDENTALS)) {
  const { rows, origin } = bitmap(outline(code, { accid }), FINE);
  out += `\n/// The pitch is at the height of row ${origin}.\npub const ${name}: (f32, [&str; ${rows.length}]) = (\n    ${origin}.0,\n    [\n${rows.map((r) => `        "${r}",`).join('\n')}\n    ],\n);\n`;
}
for (const [name, [code, value]] of Object.entries(RESTS)) {
  const { rows, origin } = bitmap(outline(code, { rest: value }), FINE);
  out += `\n/// Rest with value ${value}; the line it belongs to is at the height of row ${origin}.\npub const ${name}: (f32, [&str; ${rows.length}]) = (\n    ${origin}.0,\n    [\n${rows.map((r) => `        "${r}",`).join('\n')}\n    ],\n);\n`;
}
for (const [name, [value, drawn]] of Object.entries(OLD_RESTS)) {
  const { rows, origin } = bitmap('', FINE, drawn);
  out += `\n/// Rest with value ${value} in old prints; the line it belongs to is at the height of row ${origin}.\npub const ${name}: (f32, [&str; ${rows.length}]) = (\n    ${origin}.0,\n    [\n${rows.map((r) => `        "${r}",`).join('\n')}\n    ],\n);\n`;
}
const shape = (name, comment, { rows, origin }) =>
  `\n/// ${comment} at the height of row ${origin}.\npub const ${name}: (f32, [&str; ${rows.length}]) = (\n    ${origin}.0,\n    [\n${rows.map((r) => `        "${r}",`).join('\n')}\n    ],\n);\n`;
for (const [name, [code, ...clef]] of Object.entries(CLEFS)) {
  out += shape(name, `${clef[0]} clef; the line of its pitch is`, bitmap(outline(code, { clef }), FINE));
}
out += shape('OLD_CLEF_F', 'F clef of old prints; the line of its pitch is', bitmap('', FINE, OLD_CLEF_F));
for (const [name, [code, symbol]] of Object.entries(METERS)) {
  out += shape(name, 'Symbol of a time signature; its center is', bitmap(outline(code, { meter: `meter.sym="${symbol}"` }), FINE));
}
for (let digit = 0; digit < 10; digit++) {
  // A 1 in front, because no meter starts with 0.
  out += shape(`DIGIT_${digit}`, 'Digit of a time signature; its center is', bitmap(outline(`E08${digit}`, { meter: `meter.count="1${digit}" meter.unit="4"` }), FINE));
}
const signs = Object.entries(JUMPS).map(([name, [code, mark]]) => [name, `Sign "${mark}"`, outline(code, { mark })]);
for (const [name, text, d, drawn] of [...signs, ['OLD_SEGNO', 'Sign "segno" of old prints', '', OLD_SEGNO]]) {
  const { rows } = bitmap(d, FINE, drawn);
  out += `\n/// ${text}.\npub const ${name}: [&str; ${rows.length}] = [\n${rows.map((r) => `    "${r}",`).join('\n')}\n];\n`;
}
for (const [name, [code, comment]] of Object.entries(PEDALS)) {
  const { rows } = bitmap(outline(code), PER_SPACE);
  out += `\n/// ${comment}.\npub const ${name}: [&str; ${rows.length}] = [\n${rows.map((r) => `    "${r}",`).join('\n')}\n];\n`;
}
{
  const { rows } = bitmap('', PER_SPACE, OLD_PEDAL);
  out += `\n/// Pedal down in old prints.\npub const OLD_PEDAL: [&str; ${rows.length}] = [\n${rows.map((r) => `    "${r}",`).join('\n')}\n];\n`;
}
const target = join(dirname(fileURLToPath(import.meta.url)), '../../crates/omr-core/src/glyphs.rs');
writeFileSync(target, out);
console.log(out);

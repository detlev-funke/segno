// MusicXML -> Verovio (SVG) -> PNG + Ground Truth der Notenlinien.
// Aufruf: npm run generate   (schreibt nach testdata/fixtures)
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Resvg } from '@resvg/resvg-js';
import createVerovioModule from 'verovio/wasm';
import { VerovioToolkit } from 'verovio/esm';
import { makeScore } from './musicxml.mjs';

const OUT = join(dirname(fileURLToPath(import.meta.url)), '../../testdata/fixtures');
const PAGE = { width: 2100, height: 2970 }; // A4 in Zehntelmillimetern
const DPI = 200;

const treble = { clef: 'G', low: 29, high: 40, style: 'simple' };
const bass = { clef: 'F', low: 16, high: 27, style: 'simple' };
const SCORES = [
  {
    name: 'melody',
    title: 'Melodie',
    seed: 1,
    measures: 40,
    beats: 4,
    beatType: 4,
    fifths: 1,
    parts: [{ name: 'Flöte', staves: [treble] }],
  },
  {
    name: 'lyrics',
    title: 'Lied',
    seed: 2,
    measures: 30,
    beats: 3,
    beatType: 4,
    fifths: -3,
    parts: [{ name: 'Gesang', lyrics: true, staves: [treble] }],
  },
  {
    name: 'piano',
    title: 'Klavierstück',
    seed: 3,
    measures: 24,
    beats: 4,
    beatType: 4,
    fifths: 4,
    parts: [
      { name: 'Klavier', staves: [{ ...treble, style: 'dense', chords: true }, { ...bass, style: 'dense', chords: true }] },
    ],
  },
  {
    name: 'ledger',
    title: 'Hilfslinien',
    seed: 4,
    measures: 30,
    beats: 4,
    beatType: 4,
    fifths: 0,
    parts: [{ name: 'Violine', staves: [{ clef: 'G', low: 38, high: 48, style: 'dense' }] }],
  },
];

/** Minimaler SVG-Parser: genügt für die regelmäßige Ausgabe von Verovio. */
function parseSvg(svg) {
  const root = { tag: '#root', attrs: {}, children: [] };
  const stack = [root];
  for (const m of svg.matchAll(/<(\/?)([a-zA-Z]+)((?:\s+[\w:.-]+="[^"]*")*)\s*(\/?)>/g)) {
    const [, close, tag, rawAttrs, selfClose] = m;
    if (close) {
      stack.pop();
      continue;
    }
    const attrs = Object.fromEntries([...rawAttrs.matchAll(/([\w:.-]+)="([^"]*)"/g)].map((a) => [a[1], a[2]]));
    const node = { tag, attrs, children: [] };
    stack.at(-1).children.push(node);
    if (!selfClose) stack.push(node);
  }
  return root;
}

const hasClass = (n, c) => (n.attrs.class ?? '').split(' ').includes(c);
function* walk(node) {
  yield node;
  for (const c of node.children) yield* walk(c);
}

/** Linien jedes Notensystems in Pixeln; Verovio zeichnet sie taktweise, hier werden sie zusammengefasst. */
function staffTruth(svg, pxWidth) {
  const root = parseSvg(svg);
  const scaleNode = [...walk(root)].find((n) => hasClass(n, 'definition-scale'));
  const margin = [...walk(scaleNode)].find((n) => hasClass(n, 'page-margin'));
  const [tx, ty] = margin.attrs.transform.match(/-?[\d.]+/g).map(Number);
  const k = pxWidth / Number(scaleNode.attrs.viewBox.split(' ')[2]);
  const staves = [];
  for (const system of [...walk(margin)].filter((n) => hasClass(n, 'system'))) {
    const byTop = new Map();
    for (const staff of [...walk(system)].filter((n) => hasClass(n, 'staff'))) {
      const lines = staff.children
        .filter((c) => c.tag === 'path')
        .slice(0, 5)
        .map((p) => p.attrs.d.match(/-?[\d.]+/g).map(Number));
      if (lines.length !== 5) throw new Error(`Notensystem mit ${lines.length} Linien`);
      const top = lines[0][1];
      const entry = byTop.get(top) ?? { x0: Infinity, x1: -Infinity, ys: lines.map((l) => l[1]) };
      entry.x0 = Math.min(entry.x0, ...lines.map((l) => l[0]));
      entry.x1 = Math.max(entry.x1, ...lines.map((l) => l[2]));
      byTop.set(top, entry);
    }
    staves.push(...byTop.values());
  }
  const round = (v) => Math.round(v * 1000) / 1000;
  return staves
    .sort((a, b) => a.ys[0] - b.ys[0])
    .map((s) => ({ x0: round((s.x0 + tx) * k), x1: round((s.x1 + tx) * k), ys: s.ys.map((y) => round((y + ty) * k)) }));
}

const tk = new VerovioToolkit(await createVerovioModule());
mkdirSync(OUT, { recursive: true });
for (const score of SCORES) {
  const xml = makeScore(score);
  tk.setOptions({ pageWidth: PAGE.width, pageHeight: PAGE.height, scale: 100, header: 'none', footer: 'none', staffLineWidth: 0.26, xmlIdSeed: score.seed });
  if (!tk.loadData(xml)) throw new Error(`Verovio konnte ${score.name} nicht laden`);
  const svg = tk.renderToSVG(1);
  const width = Math.round((PAGE.width / 254) * DPI);
  // resvg kennt kein currentColor aus dem äußeren style-Block in verschachtelten SVGs
  const png = new Resvg(svg.replaceAll('currentColor', 'black'), {
    fitTo: { mode: 'width', value: width },
    background: 'white',
  }).render();
  const staves = staffTruth(svg, png.width);
  writeFileSync(join(OUT, `${score.name}.musicxml`), xml);
  writeFileSync(join(OUT, `${score.name}.png`), png.asPng());
  writeFileSync(
    join(OUT, `${score.name}.json`),
    JSON.stringify({ width: png.width, height: png.height, staves }, null, 1) + '\n',
  );
  console.log(`${score.name}: ${png.width}x${png.height}, ${staves.length} Notensysteme, ${tk.getPageCount()} Seite(n)`);
}

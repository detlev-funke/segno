// MusicXML -> Verovio (SVG) -> PNG + ground truth for staff lines, barlines, notes, rests, accidentals and dynamics.
// Usage: npm run generate   (writes to testdata/fixtures; `-- <name>...` for some of the pages)
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Resvg } from '@resvg/resvg-js';
import createVerovioModule from 'verovio/wasm';
import { VerovioToolkit } from 'verovio/esm';
import { makeScore } from './musicxml.mjs';

const OUT = join(dirname(fileURLToPath(import.meta.url)), '../../testdata/fixtures');
const PAGE = { width: 2100, height: 2970 }; // A4 in tenths of a millimeter
const DPI = 200;

const treble = { clef: 'G', low: 29, high: 40, style: 'simple' };
const bass = { clef: 'F', low: 16, high: 27, style: 'simple' };
const SCORES = [
  {
    name: 'melody',
    title: 'Melody',
    seed: 1,
    measures: 40,
    bars: { 7: 'double', 13: 'repeat-start', 21: 'repeat-end' },
    dynamics: { 1: 'p', 5: 'mf', 9: 'f', 14: 'pp', 18: 'mp', 22: 'ff', 26: 'p', 30: 'f', 34: 'mf', 38: 'p' },
    beats: 4,
    beatType: 4,
    fifths: 1,
    parts: [{ name: 'Flute', staves: [{ ...treble, breaths: 0.07 }] }],
  },
  {
    name: 'lyrics',
    title: 'Song',
    seed: 2,
    measures: 30,
    beats: 3,
    beatType: 4,
    fifths: -3,
    parts: [{ name: 'Voice', lyrics: true, staves: [{ ...treble, curves: true }] }],
  },
  {
    name: 'songsheet',
    title: 'Song sheet',
    seed: 21,
    measures: 12,
    words: true,
    beats: 4,
    beatType: 4,
    fifths: 1,
    parts: [{ name: 'Voice', lyrics: true, staves: [treble] }],
  },
  {
    name: 'chords',
    title: 'Song with chords',
    seed: 8,
    measures: 30,
    beats: 4,
    beatType: 4,
    fifths: 2,
    parts: [
      {
        name: 'Voice',
        symbols: ['D', 'G', 'A', 'A7', 'Bm', 'F♯m', 'Em7', 'Gmaj7', 'D/F♯', 'A/C♯', 'Asus4', 'Gadd9', 'B♭', 'C', 'Cdim', 'E7', 'G6', 'C♯m7', 'E♭', 'F'],
        staves: [treble],
      },
    ],
  },
  {
    name: 'piano',
    title: 'Piano piece',
    seed: 3,
    measures: 24,
    bars: { 2: 'double', 8: 'repeat-start', 13: 'repeat-end' },
    dynamics: { 1: 'f', 3: 'p', 5: 'mf', 7: 'pp', 9: 'mp', 11: 'ff', 13: 'p' },
    beats: 4,
    beatType: 4,
    fifths: 4,
    parts: [
      { name: 'Piano', staves: [{ ...treble, style: 'dense', chords: true }, { ...bass, style: 'dense', chords: true }] },
    ],
  },
  {
    name: 'ledger',
    title: 'Ledger lines',
    seed: 4,
    measures: 30,
    beats: 4,
    beatType: 4,
    fifths: 0,
    parts: [{ name: 'Violin', staves: [{ clef: 'G', low: 38, high: 48, style: 'dense' }] }],
  },
  {
    name: 'rhythm',
    title: 'Rests and flags',
    seed: 5,
    measures: 28,
    beats: 4,
    beatType: 4,
    fifths: -1,
    parts: [{ name: 'Clarinet', staves: [{ ...treble, style: 'mixed', rests: 0.35 }] }],
  },
  {
    name: 'trio',
    title: 'Trio',
    seed: 6,
    measures: 20,
    beats: 6,
    beatType: 8,
    fifths: 2,
    parts: [
      { name: 'Violin', staves: [{ ...treble, style: 'mixed' }] },
      { name: 'Viola', staves: [{ clef: 'C', low: 23, high: 34, style: 'mixed' }] },
      { name: 'Cello', staves: [{ ...bass, style: 'mixed' }] },
    ],
  },
  {
    // The violin is printed much smaller than the piano.
    name: 'sonata',
    title: 'Sonata',
    seed: 13,
    measures: 17,
    beats: 4,
    beatType: 4,
    fifths: 1,
    parts: [
      { name: 'Violin', staves: [{ ...treble, size: 57, style: 'mixed' }] },
      { name: 'Piano', staves: [{ ...treble, style: 'mixed', chords: true }, { ...bass, style: 'mixed' }] },
    ],
  },
  {
    name: 'slurs',
    title: 'Ties and slurs',
    seed: 7,
    measures: 26,
    dynamics: { 2: 'p', 10: 'mf', 18: 'f' },
    wedges: { 4: 'crescendo', 7: 'diminuendo', 13: 'crescendo', 16: 'diminuendo', 21: 'crescendo' },
    beats: 4,
    beatType: 4,
    fifths: -2,
    parts: [{ name: 'Piano', staves: [{ ...treble, chords: true, curves: true }, { ...bass, curves: true }] }],
  },
  {
    name: 'graces',
    title: 'Grace notes',
    seed: 8,
    measures: 26,
    beats: 3,
    beatType: 4,
    fifths: 1,
    parts: [{ name: 'Piano', staves: [{ ...treble, graces: 0.3 }, { ...bass, graces: 0.15 }] }],
  },
  {
    name: 'marks',
    title: 'Articulations',
    seed: 9,
    measures: 28,
    dynamics: { 3: 'p', 12: 'f', 20: 'mf' },
    beats: 4,
    beatType: 4,
    fifths: 1,
    parts: [{ name: 'Piano', staves: [{ ...treble, chords: true, marks: 0.4 }, { ...bass, marks: 0.4 }] }],
  },
  {
    name: 'fingers',
    title: 'Fingerings',
    seed: 14,
    measures: 26,
    dynamics: { 2: 'p', 9: 'f' },
    beats: 3,
    beatType: 4,
    fifths: -2,
    parts: [{ name: 'Piano', staves: [{ ...treble, chords: true, fingers: 0.5 }, { ...bass, fingers: 0.4 }] }],
  },
  {
    name: 'ornaments',
    title: 'Arpeggios, octave lines and dashed slurs',
    seed: 12,
    measures: 26,
    beats: 4,
    beatType: 4,
    fifths: 2,
    parts: [
      {
        name: 'Piano',
        staves: [
          { ...treble, chords: true, curves: true, dashed: 0.6, arpeggios: 0.4, octaves: [[3, 3, 1], [8, 10, 1], [17, 18, 1]] },
          { ...bass, chords: true, arpeggios: 0.4, octaves: [[5, 6, -1], [14, 14, -1], [22, 24, -1]] },
        ],
      },
    ],
  },
];

/** Lines of text around the staves: [text, size, x, y, anchor, style], in tenths of a millimeter. The words are made up. */
const WORDS = [
  ['The Garden in the Morning', 74, 1050, 190, 'middle', 'bold'],
  ['An old song of the river', 44, 1050, 262, 'middle', 'normal'],
  ['Music: John Miller (1812–1875)', 38, 1960, 345, 'end', 'normal'],
  ['Words: Anna Winter', 38, 140, 345, 'start', 'normal'],
  ...[
    ['2. The morning light is on the hill,', 'and all the birds are singing;', 'the river and the wind are still,', 'and far the bells are ringing.'],
    ['3. The children come along the road', 'with flowers from the meadow,', 'and every man puts down his load', 'to rest within the shadow.'],
  ].flatMap((verse, i) => verse.map((line, k) => [line, 46, 200, 1500 + 340 * i + 64 * k, 'start', 'normal'])),
  ['© 2004 by Garden Music, London. All rights reserved.', 32, 1050, 2800, 'middle', 'normal'],
];
const written = () => {
  const lines = WORDS.map(([text, size, x, y, anchor, style]) => `<text x="${x}" y="${y}" font-family="Liberation Serif" font-size="${size}" text-anchor="${anchor}" font-weight="${style}">${text}</text>`);
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${PAGE.width}" height="${PAGE.height}" viewBox="0 0 ${PAGE.width} ${PAGE.height}">${lines.join('')}</svg>`;
};

/** A piece on several pages, in which not every part has a staff in every line. */
const DOCUMENTS = [
  {
    name: 'duet',
    title: 'Duet',
    seed: 11,
    measures: 34,
    breaks: { 5: 'system', 9: 'system', 13: 'system', 17: 'page', 21: 'system', 25: 'system', 30: 'system' },
    bars: { 4: 'double', 5: 'repeat-start', 11: 'double', 19: 'repeat-end', 26: 'double', 29: 'double' },
    keys: { 12: 2, 21: -1, 27: 0 },
    endings: [[16, 19, '1', 'stop'], [20, 20, '2', 'discontinue'], [22, 22, '1, 2', 'stop'], [23, 24, '3', 'stop']],
    signs: { 5: 'segno', 14: 'tocoda', 24: 'D.C. al Fine', 26: 'Fine', 29: 'D.S. al Coda', 30: 'coda' },
    beats: 4,
    beatType: 4,
    fifths: -1,
    parts: [
      { name: 'Soprano', absent: [[1, 4], [17, 20]], staves: [{ ...treble, curves: true }] },
      { name: 'Bass', absent: [[1, 8], [25, 29]], staves: [{ ...bass, curves: true }] },
      { name: 'Piano', staves: [{ ...treble, chords: true, curves: true }, { ...bass, curves: true }] },
    ],
  },
];

/** Minimal SVG parser, sufficient for the regular output of Verovio. */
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

/** Lines and noteheads of each staff in pixels; Verovio draws them per measure, here they are joined. */
function pageTruth(svg, pxWidth) {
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
      if (lines.length !== 5) throw new Error(`Staff with ${lines.length} lines`);
      const top = lines[0][1];
      const entry = byTop.get(top) ?? { x0: Infinity, x1: -Infinity, ys: lines.map((l) => l[1]) };
      entry.x0 = Math.min(entry.x0, ...lines.map((l) => l[0]));
      entry.x1 = Math.max(entry.x1, ...lines.map((l) => l[2]));
      byTop.set(top, entry);
    }
    staves.push(...byTop.values());
  }
  const round = (v) => Math.round(v * 1000) / 1000;
  staves.sort((a, b) => a.ys[0] - b.ys[0]);
  return {
    staves: staves.map((s) => ({ x0: round((s.x0 + tx) * k), x1: round((s.x1 + tx) * k), ys: s.ys.map((y) => round((y + ty) * k)) })),
    barlines: barlineTruth(margin, staves).map((b) => ({ ...b, x: round((b.x + tx) * k) })),
    dynamics: dynamicTruth(root, margin).map((d) => ({ ...d, x: round((d.x + tx) * k), y: round((d.y + ty) * k) })),
    hairpins: hairpinTruth(margin).map(({ opens, from, to }) => ({ opens, from: [round((from[0] + tx) * k), round((from[1] + ty) * k)], to: [round((to[0] + tx) * k), round((to[1] + ty) * k)] })),
    accidentals: accidentalTruth(margin, staves).map((a) => ({ ...a, x: round((a.x + tx) * k), y: round((a.y + ty) * k) })),
    rests: restTruth(root, margin, staves).map((r) => ({ ...r, x: round((r.x + tx) * k), y: round((r.y + ty) * k) })),
    heads: headTruth(margin, staves).map(({ id, ...h }) => ({ ...h, x: round((h.x + tx) * k), y: round((h.y + ty) * k) })),
    curves: curveTruth(margin, headTruth(margin, staves)),
    articulations: articulationTruth(root, margin).map((a) => ({ ...a, x: round((a.x + tx) * k), y: round((a.y + ty) * k) })),
  };
}

/** Barlines of each staff: center of all strokes and kind. */
function barlineTruth(margin, staves) {
  const out = [];
  for (const bar of [...walk(margin)].filter((n) => hasClass(n, 'barLine'))) {
    const strokes = bar.children
      .filter((c) => c.tag === 'path')
      .map((c) => ({ v: c.attrs.d.match(/-?[\d.]+/g).map(Number), width: Number(c.attrs['stroke-width']) }));
    const dots = bar.children.filter((c) => c.tag !== 'path');
    staves.forEach((s, staff) => {
      const own = strokes.filter(({ v }) => Math.min(v[1], v[3]) <= s.ys[0] + 1 && Math.max(v[1], v[3]) >= s.ys[4] - 1);
      if (own.length === 0) return;
      const x0 = Math.min(...own.map((o) => o.v[0] - o.width / 2));
      const x1 = Math.max(...own.map((o) => o.v[0] + o.width / 2));
      const heavy = own.some((o) => o.width > 1.8 * Math.min(...own.map((p) => p.width)));
      const dotX = dots.map((d) => Number(d.attrs.cx ?? d.attrs.transform?.match(/-?[\d.]+/g)[0]));
      let kind = heavy ? 'final' : own.length > 1 ? 'double' : 'single';
      if (dotX.length) kind = dotX[0] < x0 ? 'repeat-end' : 'repeat-start';
      out.push({ staff, kind, x: (x0 + x1) / 2 });
    });
  }
  return out.sort((a, b) => a.staff - b.staff || a.x - b.x);
}

/** Dynamics as one SMuFL glyph each. */
const DYNAMICS = { E520: 'p', E522: 'f', E52B: 'pp', E52C: 'mp', E52D: 'mf', E52F: 'ff', E4CE: ',' };

/** Outlines of the glyphs by id, and the center of a glyph used on the page. */
function glyphCenters(root) {
  const outlines = Object.fromEntries([...walk(root)].filter((n) => n.tag === 'path' && n.attrs.id).map((n) => [n.attrs.id, n.attrs.d]));
  return (use) => {
    const id = use.attrs['xlink:href'].slice(1);
    const v = outlines[id].match(/-?[\d.]+/g).map(Number);
    const [x, y, scale] = use.attrs.transform.match(/-?[\d.]+/g).map(Number);
    const mid = (values) => (Math.min(...values) + Math.max(...values)) / 2;
    return {
      code: id.slice(0, 4),
      x: x + scale * mid(v.filter((_, i) => i % 2 === 0)),
      y: y - scale * mid(v.filter((_, i) => i % 2 === 1)),
    };
  };
}

/** Left and right end of each hairpin on its middle line, and whether it opens to the right. */
function hairpinTruth(margin) {
  return [...walk(margin)].filter((n) => hasClass(n, 'hairpin')).map((n) => {
    const p = n.children.find((c) => c.tag === 'polyline').attrs.points.trim().split(/\s+/).map((q) => q.split(',').map(Number));
    const [tip, open] = [p[1], [p[0][0], (p[0][1] + p[2][1]) / 2]];
    const opens = open[0] > tip[0];
    return { opens, from: opens ? tip : open, to: opens ? open : tip };
  });
}

/** Center of each dynamic mark and breath mark. */
function dynamicTruth(root, margin) {
  const center = glyphCenters(root);
  return [...walk(margin)].filter((n) => hasClass(n, 'dynam') || hasClass(n, 'breath')).map((n) => {
    const { code, x, y } = center(n.children.find((c) => c.tag === 'use'));
    return { mark: DYNAMICS[code], x, y };
  });
}

const ARTICULATIONS = { E4A0: 'accent', E4A1: 'accent', E4A2: 'staccato', E4A3: 'staccato', E4A4: 'tenuto', E4A5: 'tenuto', E4AC: 'marcato', E4AD: 'marcato', E4C0: 'fermata', E4C1: 'fermata' };

/** Center of each articulation and fermata. */
function articulationTruth(root, margin) {
  const center = glyphCenters(root);
  return [...walk(margin)].filter((n) => hasClass(n, 'artic') || hasClass(n, 'fermata')).flatMap((n) =>
    [...walk(n)].filter((c) => c.tag === 'use').map((use) => {
      const { code, x, y } = center(use);
      if (!ARTICULATIONS[code]) throw new Error(`Unknown articulation ${code}`);
      return { kind: ARTICULATIONS[code], x, y };
    }),
  );
}

const RESTS = { E4E3: 1, E4E4: 2, E4E5: 4, E4E6: 8, E4E7: 16 };

/** Center of each rest with its value (4 = quarter) and number of dots. */
function restTruth(root, margin, staves) {
  const center = glyphCenters(root);
  const out = [];
  for (const staff of [...walk(margin)].filter((n) => hasClass(n, 'staff'))) {
    const index = staffIndex(staff, staves);
    for (const rest of [...walk(staff)].filter((n) => hasClass(n, 'rest') || hasClass(n, 'mRest'))) {
      const { code, x, y } = center(rest.children.find((c) => c.tag === 'use'));
      out.push({ staff: index, value: RESTS[code], dots: Number(rest.attrs['data-dots'] ?? 0), x, y });
    }
  }
  return out;
}

function staffIndex(staff, staves) {
  const top = Number(staff.children.find((c) => c.tag === 'path').attrs.d.match(/-?[\d.]+/g)[1]);
  return staves.findIndex((s) => s.ys[0] === top);
}

/** Units of the music font in one staff spacing. */
const UNITS = 250;

/** SMuFL noteheads with their width in staff spacings (Bravura/Leipzig). Grace notes are smaller. */
const HEADS = { E0A2: ['whole', 1.69], E0A3: ['hollow', 1.18], E0A4: ['filled', 1.18] };

/**
 * Center of each notehead with its staff, step (half staff spacings above the middle line), note value
 * (4 = quarter) and number of dots, and for grace notes whether their stem has a slash.
 */
function headTruth(margin, staves) {
  const heads = [];
  for (const staff of [...walk(margin)].filter((n) => hasClass(n, 'staff'))) {
    const index = staffIndex(staff, staves);
    const { ys } = staves[index];
    const spacing = (ys[4] - ys[0]) / 4;
    const noteOf = new Map([...walk(staff)].filter((n) => hasClass(n, 'note')).flatMap((n) => [...walk(n)].map((h) => [h, n.attrs.id])));
    // The value belongs to the note or to the whole chord.
    const values = new Map();
    for (const kind of ['chord', 'note']) {
      for (const n of [...walk(staff)].filter((n) => hasClass(n, kind) && n.attrs['data-dur'])) {
        const value = { value: Number(n.attrs['data-dur']), dots: Number(n.attrs['data-dots'] ?? 0) };
        const grace = { acc: 'plain', unacc: 'slash' }[n.attrs['data-grace']];
        if (grace) value.grace = grace;
        [...walk(n)].filter((h) => hasClass(h, 'notehead')).forEach((h) => values.has(h) || values.set(h, value));
      }
    }
    for (const head of [...walk(staff)].filter((n) => hasClass(n, 'notehead'))) {
      for (const use of head.children.filter((c) => c.tag === 'use')) {
        const [kind, width] = HEADS[use.attrs['xlink:href'].slice(1, 5)];
        const [x, y, scale] = use.attrs.transform.match(/-?[\d.]+/g).map(Number);
        heads.push({ id: noteOf.get(head), staff: index, step: Math.round((2 * (ys[2] - y)) / spacing), kind, ...values.get(head), x: x + (width * UNITS * scale) / 2, y });
      }
    }
  }
  return heads;
}

/** SMuFL accidentals with their width in staff spacings (Leipzig). */
const ACCIDENTALS = { E260: ['flat', 0.8], E261: ['natural', 0.7], E262: ['sharp', 1.0] };

/** Accidentals of notes and key signatures: center, with y at the height of the pitch. */
function accidentalTruth(margin, staves) {
  const out = [];
  for (const staff of [...walk(margin)].filter((n) => hasClass(n, 'staff'))) {
    const index = staffIndex(staff, staves);
    const { ys } = staves[index];
    const spacing = (ys[4] - ys[0]) / 4;
    for (const sign of [...walk(staff)].filter((n) => hasClass(n, 'accid') || hasClass(n, 'keyAccid'))) {
      for (const use of sign.children.filter((c) => c.tag === 'use')) {
        const [kind, width] = ACCIDENTALS[use.attrs['xlink:href'].slice(1, 5)];
        const [x, y, scale] = use.attrs.transform.match(/-?[\d.]+/g).map(Number);
        out.push({ staff: index, step: Math.round((2 * (ys[2] - y)) / spacing), kind, x: x + (width * UNITS * scale) / 2, y });
      }
    }
  }
  return out;
}

/** Ties and slurs with the indices of the heads they connect; null if the end is not on the page. */
function curveTruth(margin, heads) {
  const seen = new Set();
  return [...walk(margin)].filter((n) => hasClass(n, 'tie') || hasClass(n, 'slur')).flatMap((n) => {
    const [from, to] = ['data-startid', 'data-endid'].map((k) => heads.findIndex((h) => `#${h.id}` === n.attrs[k]));
    const key = `${n.attrs['data-startid']} ${n.attrs['data-endid']}`;
    // At the end of a line, a curve is divided in two.
    const path = n.children.find((c) => c.tag === 'path');
    if (!path || seen.has(key)) return [];
    seen.add(key);
    const [, y0, , y1] = path.attrs.d.match(/-?[\d.]+/g).map(Number);
    const dashed = path.attrs['stroke-dasharray'] ? { dashed: true } : {};
    return [{ kind: hasClass(n, 'tie') ? 'tie' : 'slur', ...dashed, from: from < 0 ? null : from, to: to < 0 ? null : to, above: y1 < y0 }];
  });
}

const tk = new VerovioToolkit(await createVerovioModule());
mkdirSync(OUT, { recursive: true });
const OPTIONS = { pageWidth: PAGE.width, pageHeight: PAGE.height, scale: 100, header: 'none', footer: 'none', staffLineWidth: 0.26, breaks: 'auto', condense: 'auto', svgAdditionalAttribute: ['note@dur', 'note@dots', 'note@grace', 'chord@dur', 'chord@dots', 'rest@dur', 'rest@dots', 'slur@startid', 'slur@endid', 'tie@startid', 'tie@endid'] };

function drawPng(svg) {
  const width = Math.round((PAGE.width / 254) * DPI);
  // resvg does not resolve currentColor from the outer style block in nested SVGs
  // The accidentals of chord symbols are in a font that Resvg does not know.
  const sign = (all, content) => (/\uea64|\uea66/.test(content) ? `<tspan font-family="DejaVu Sans" font-size="405px">${content.replace('\uea64', '♭').replace('\uea66', '♯')}</tspan>` : all);
  const drawn = svg.replaceAll('currentColor', 'black').replace(/<tspan font-family="Leipzig"[^>]*>([^<]*)<\/tspan>/g, sign);
  // Prints have digits with serifs for the fingers.
  const digits = drawn.replace(/(<g [^>]*class="fing"[^>]*>\s*<text )/g, '$1font-family="Liberation Serif" font-weight="bold" ');
  return new Resvg(digits, {
    fitTo: { mode: 'width', value: width },
    background: 'white',
  }).render();
}

// Without names, all pages
const names = process.argv.slice(2);
const chosen = (scores) => scores.filter((s) => !names.length || names.includes(s.name));
for (const score of chosen(SCORES)) {
  const xml = makeScore(score);
  tk.setOptions({ ...OPTIONS, pageMarginTop: score.words ? 450 : 50, xmlIdSeed: score.seed });
  // Verovio prints them although they are hidden.
  const shown = xml.replace(/<degree print-object="no">.*?<\/degree>/g, '');
  if (!tk.loadData(shown)) throw new Error(`Verovio could not load ${score.name}`);
  const svg = tk.renderToSVG(1);
  const png = drawPng(score.words ? written().replace('</svg>', `${svg.replace(/<\?xml.*?\?>/, '')}</svg>`) : svg);
  const signature = { clefs: score.parts.flatMap((p) => p.staves.map((s) => s.clef)), fifths: score.fifths, beats: score.beats, beat_type: score.beatType };
  const truth = { signature, ...pageTruth(svg, png.width) };
  // Only one page has them.
  if (!truth.articulations.length) delete truth.articulations;
  writeFileSync(join(OUT, `${score.name}.musicxml`), xml);
  writeFileSync(join(OUT, `${score.name}.png`), png.asPng());
  writeFileSync(
    join(OUT, `${score.name}.json`),
    JSON.stringify({ width: png.width, height: png.height, ...truth }, null, 1)
      // One line per list of numbers and per notehead
      .replace(/\[\s+([-\d.,\s]+?)\s+\]/g, (_, v) => `[${v.replace(/\s+/g, ' ')}]`)
      .replace(/\{\s+("(?:staff|mark|kind)"[^}]*?)\s+\}/g, (_, v) => `{ ${v.replace(/\s+/g, ' ')} }`) + '\n',
  );
  console.log(`${score.name}: ${png.width}x${png.height}, ${truth.staves.length} staves, ${truth.barlines.length} barlines, ${truth.heads.length} heads, ${truth.dynamics.length} dynamics, ${truth.accidentals.length} accidentals, ${truth.rests.length} rests, ${truth.curves.length} curves, ${tk.getPageCount()} page(s)`);
}

for (const score of chosen(DOCUMENTS)) {
  const xml = makeScore(score);
  const options = { ...OPTIONS, breaks: 'encoded', xmlIdSeed: score.seed };
  tk.setOptions({ ...options, condense: 'auto' });
  if (!tk.loadData(xml)) throw new Error(`Verovio could not load ${score.name}`);
  // Leaves out the parts that do not play in a line.
  const mei = tk.getMEI().replace('<scoreDef', '<scoreDef optimize="true"');
  tk.setOptions({ ...options, condense: 'encoded', condenseFirstPage: true, condenseNotLastSystem: false });
  tk.loadData(mei);
  writeFileSync(join(OUT, `${score.name}.musicxml`), xml);
  for (let page = 1; page <= tk.getPageCount(); page++) writeFileSync(join(OUT, `${score.name}-${page}.png`), drawPng(tk.renderToSVG(page)).asPng());
  console.log(`${score.name}: ${tk.getPageCount()} pages`);
}

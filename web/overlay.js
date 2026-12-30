// The recognized symbols on top of the image: drawing them, and finding the one at a point.
import { bracketOf, keySigns, notation, tipOf, wavesOf, wedge } from './notation.js';
import { centerY, ends, lineY, printed, spacingAt, stepY } from './geometry.js';

export const LAYERS = [
  ['notes', 'Notes'],
  ['values', 'Note values'],
  ['rests', 'Rests'],
  ['curves', 'Ties and slurs'],
  ['signatures', 'Clefs and time signature'],
  ['changes', 'Clef changes'],
  ['keychanges', 'Key changes'],
  ['accidentals', 'Accidentals'],
  ['dynamics', 'Dynamics'],
  ['directions', 'Tempo and expression'],
  ['articulations', 'Articulations, ornaments'],
  ['fingerings', 'Fingerings'],
  ['hairpins', 'Crescendo and diminuendo'],
  ['octaves', 'Octave lines'],
  ['pedallines', 'Pedal brackets'],
  ['trilllines', 'Wavy lines of trills'],
  ['chords', 'Chord symbols'],
  ['endings', 'Endings of repeats'],
  ['jumps', 'Segno, coda, D.C.'],
  ['lyrics', 'Lyrics'],
  ['texts', 'Title, verses, other text'],
  ['barlines', 'Barlines'],
  ['measures', 'Measures that do not add up'],
  ['staves', 'Staves'],
];

export const el = (name, attributes, text) => {
  const e = document.createElementNS('http://www.w3.org/2000/svg', name);
  for (const [k, v] of Object.entries(attributes)) e.setAttribute(k, v);
  if (text !== undefined) e.textContent = text;
  return e;
};

const PAD = 3;
const box = (x, y, w, h) => el('rect', { x: x - PAD, y: y - PAD, width: w + 2 * PAD, height: h + 2 * PAD, rx: 3 });
const centered = (r) => box(r.x - r.w, r.y - r.h, 2 * r.w, 2 * r.h);

/** Shape of a symbol in its layer. */
export const SHAPES = {
  staves: (s) => {
    const g = el('g', { fill: 'none', 'stroke-width': Math.max(1.5, s.s * 0.14) });
    g.append(...printed(s).map((l) => el('polyline', { points: l.join(' ') })));
    return g;
  },
  measures: ({ from: [x0, a, b], to: [x1, c, d] }) => el('polygon', { points: `${x0},${a} ${x1},${c} ${x1},${d} ${x0},${b}`, 'fill-opacity': 0.35 }),
  barlines: (b) => el('line', { x1: b.x, x2: b.x, y1: b.y - 2.2 * b.s, y2: b.y + 2.2 * b.s, 'stroke-width': b.s * 0.4 }),
  curves: (c) => {
    const dashes = c.dashed ? { 'stroke-dasharray': `${0.6 * c.s} ${0.7 * c.s}` } : {};
    const g = el('g', { fill: 'none', 'stroke-width': Math.max(2, c.s * 0.26), 'stroke-linecap': 'round', ...dashes });
    g.append(...c.parts.map((p) => el('polyline', { points: p.join(' ') })));
    return g;
  },
  hairpins: (h) => el('polyline', { points: wedge(h).join(' '), fill: 'none', 'stroke-width': Math.max(2, h.s * 0.26), 'stroke-linecap': 'round', 'stroke-linejoin': 'round' }),
  octaves: (o) => {
    const [[x0, y0], [x1, y1]] = [o.from, o.to];
    const g = el('g', { fill: 'none', 'stroke-width': Math.max(2, o.s * 0.26), 'stroke-linejoin': 'round' });
    // The hook points to the notes.
    const points = [[x0 + 1.3 * o.s, y0], [x1, y1], [x1, y1 + (o.above ? 1 : -1) * o.s]];
    g.append(el('polyline', { points: points.join(' ') }), el('text', { x: x0, y: y0 + 0.7 * o.s, 'font-size': 2 * o.s, class: 'syllable' }, '8'));
    return g;
  },
  pedallines: (l) => el('polyline', { points: bracketOf(l).join(' '), fill: 'none', 'stroke-width': Math.max(2, l.s * 0.26), 'stroke-linejoin': 'round' }),
  trilllines: (l) => el('path', { d: wavesOf(l), fill: 'none', 'stroke-width': Math.max(2, l.s * 0.26) }),
  endings: (e) => {
    const [[x0, y0], [x1, y1]] = [e.from, e.to];
    const points = [e.begins && [x0, y0 + 1.6 * e.s], [x0, y0], [x1, y1], e.closed && [x1, y1 + 1.6 * e.s]].filter(Boolean);
    return el('polyline', { points: points.join(' '), fill: 'none', 'stroke-width': Math.max(2, e.s * 0.26), 'stroke-linejoin': 'round' });
  },
  jumps: centered,
  signatures: centered,
  changes: centered,
  keychanges: centered,
  dynamics: centered,
  directions: centered,
  articulations: centered,
  fingerings: centered,
  rests: centered,
  lyrics: centered,
  texts: centered,
  chords: centered,
  accidentals: (a) => box(a.x - a.w, a.y - a.above, 2 * a.w, a.above + a.below),
  notes: (n) => el('ellipse', { cx: n.x, cy: n.y, rx: n.s * 0.72, ry: n.s * 0.52, transform: `rotate(-22 ${n.x} ${n.y})` }),
};

/** Color of a confidence in percent: red, over amber at 50, to blue. Readable without telling red from green. */
export function shade(sure) {
  const stops = [[200, 30, 30], [217, 130, 0], [20, 105, 190]];
  const t = Math.min(1.999, Math.max(0, sure / 50));
  const [a, b] = [stops[Math.floor(t)], stops[Math.floor(t) + 1]];
  return `rgb(${a.map((v, i) => Math.round(v + (b[i] - v) * (t % 1))).join(' ')})`;
}

export function draw(svg, page) {
  svg.replaceChildren();
  if (!page) return;
  for (const name of ['measures', 'staves', 'barlines', 'curves', 'hairpins', 'octaves', 'pedallines', 'trilllines', 'endings', 'signatures', 'changes', 'keychanges', 'dynamics', 'directions', 'articulations', 'fingerings', 'jumps', 'chords', 'lyrics', 'texts', 'rests', 'accidentals', 'notes']) {
    const line = ['staves', 'barlines', 'curves', 'hairpins', 'octaves', 'pedallines', 'trilllines', 'endings'].includes(name);
    const g = el('g', { id: `layer-${name}`, stroke: `var(--${name})`, fill: line ? 'none' : `var(--${name})`, 'stroke-width': 2 });
    for (const item of page[name]) {
      const shape = { lyrics: syllable, chords: chord, endings: ending, jumps: labeled((j) => j.kind), directions: labeled((d) => d.text), texts: labeled((t) => t.text), fingerings: labeled((f) => f.digit), keychanges: labeled((k) => keySigns(k.key)) }[name]?.(item) ?? SHAPES[name](item);
      if (item.sure !== undefined) shape.style.setProperty('--sure', shade(item.sure));
      g.append(shape);
    }
    // Curves that go on on another page belong to no pair of notes here, so they can only be seen.
    if (name === 'curves') g.append(...page.opencurves.map((c) => SHAPES.curves({ parts: [c.points], s: page.staves[c.staff].s })));
    svg.append(g);
  }
  const fresh = el('g', { id: 'notation' });
  fresh.innerHTML = notation(page, { inPlace: true, tint: (item) => shade(item.sure) });
  svg.append(values(page), fresh, el('g', { id: 'selection' }), el('g', { id: 'ghost' }));
}

/** The syllable that was read, below the printed one, or in its place if there is none. */
function syllable(item) {
  const g = el('g', {});
  const { x, y, h } = item;
  g.append(centered(item), el('text', { x, y: y + (item.added ? 0.5 : 2.2) * h, 'font-size': 1.35 * h }, `${item.text}${item.hyphen ? '-' : ''}`));
  const n = item.number;
  if (n) g.append(centered({ ...n, h }), el('text', { x: n.x, y: n.y + (item.added ? 0.5 : 2.2) * h, 'font-size': 1.35 * h }, n.text));
  return g;
}

/** The chord symbol that was read, above the printed one, or in its place if there is none. */
function chord(item) {
  const g = el('g', item.known ? {} : { class: 'unknown' });
  const y = item.y + (item.added ? 0.7 : -1.25) * item.h;
  g.append(centered(item), el('text', { x: item.x, y, 'font-size': 2.2 * item.h }, item.text));
  return g;
}

/** The bracket with the numbers that were read. */
function ending(item) {
  const g = el('g', {});
  const { from, s } = item;
  g.append(SHAPES.endings(item), el('text', { x: from[0] + 0.6 * s, y: from[1] - 0.4 * s, 'font-size': 1.5 * s }, item.numbers.join(', ')));
  return g;
}

/** Symbols with a text above them that tells what was read. */
const labeled = (text) => (item) => {
  const g = el('g', {});
  g.append(centered(item), el('text', { x: item.x, y: item.y - item.h - PAD - 2, 'font-size': 1.2 * item.h + 6 }, text(item)));
  return g;
};

/** Notes of a chord share one label, on the side without the stem. */
function values(page) {
  const g = el('g', { id: 'layer-values', fill: 'var(--values)', 'font-weight': 700, 'text-anchor': 'middle', 'font-family': 'system-ui, sans-serif' });
  const labels = new Map();
  for (const n of page.notes) {
    const other = labels.get(n.chord);
    if (!other || (n.stem !== 'down' ? n.y > other.y : n.y < other.y)) labels.set(n.chord, n);
  }
  for (const n of labels.values()) {
    const y = n.stem === 'down' ? n.y - 0.85 * n.s : n.y + 1.9 * n.s;
    g.append(el('text', { x: n.x, y, 'font-size': n.s * 1.35 }, n.value + '.'.repeat(n.dots)));
  }
  return g;
}

/** Distance of a point from a symbol, 0 inside of it. */
const DISTANCE = {
  notes: (n, x, y) => Math.max(0, Math.hypot(n.x - x, (n.y - y) * 1.3) - 0.6 * n.s),
  rests: (r, x, y) => outside(x, y, r.x - r.w, r.y - r.h, r.x + r.w, r.y + r.h),
  signatures: (r, x, y) => outside(x, y, r.x - r.w, r.y - r.h, r.x + r.w, r.y + r.h),
  changes: (r, x, y) => outside(x, y, r.x - r.w, r.y - r.h, r.x + r.w, r.y + r.h),
  keychanges: (r, x, y) => outside(x, y, r.x - r.w, r.y - r.h, r.x + r.w, r.y + r.h),
  jumps: (r, x, y) => outside(x, y, r.x - r.w, r.y - r.h, r.x + r.w, r.y + r.h),
  articulations: (r, x, y) => outside(x, y, r.x - r.w, r.y - r.h, r.x + r.w, r.y + r.h),
  fingerings: (r, x, y) => outside(x, y, r.x - r.w, r.y - r.h, r.x + r.w, r.y + r.h),
  directions: (r, x, y) => outside(x, y, r.x - r.w, r.y - r.h, r.x + r.w, r.y + r.h),
  texts: (r, x, y) => outside(x, y, r.x - r.w, r.y - r.h, r.x + r.w, r.y + r.h),
  dynamics: (r, x, y) => outside(x, y, r.x - r.w, r.y - r.h, r.x + r.w, r.y + r.h),
  lyrics: (r, x, y) => Math.min(...[r, r.number].map((b) => (b ? outside(x, y, b.x - b.w, b.y - r.h, b.x + b.w, b.y + r.h) : Infinity))),
  chords: (r, x, y) => outside(x, y, r.x - r.w, r.y - r.h, r.x + r.w, r.y + r.h),
  accidentals: (a, x, y) => outside(x, y, a.x - a.w, a.y - a.above, a.x + a.w, a.y + a.below),
  barlines: (b, x, y) => outside(x, y, b.x, b.y - 2.2 * b.s, b.x, b.y + 2.2 * b.s),
  hairpins: (h, x, y) => outside(x, y, h.from[0], h.y - h.opening / 2, h.to[0], h.y + h.opening / 2),
  octaves: (o, x, y) => Math.min(along([o.from, o.to], x, y), outside(x, y, o.from[0], o.from[1] - 0.8 * o.s, o.from[0] + 1.2 * o.s, o.from[1] + 0.8 * o.s)),
  pedallines: (l, x, y) => along(bracketOf(l), x, y),
  trilllines: (l, x, y) => Math.max(0, along([l.from, l.to], x, y) - 0.35 * l.s),
  endings: (e, x, y) => Math.min(along([e.from, e.to], x, y), outside(x, y, e.from[0], e.from[1], e.from[0] + 2 * e.s, e.from[1] + 1.6 * e.s)),
  curves: (c, x, y) => Math.max(0, Math.min(...c.parts.map((p) => along(p, x, y))) - 0.15 * c.s),
};
/** Distance from a line through several points. */
const along = (points, x, y) =>
  Math.min(
    ...points.slice(1).map(([bx, by], i) => {
      const [ax, ay] = points[i];
      const [dx, dy] = [bx - ax, by - ay];
      const t = Math.min(1, Math.max(0, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy || 1)));
      return Math.hypot(ax + t * dx - x, ay + t * dy - y);
    }),
  );
const outside = (x, y, x0, y0, x1, y1) => Math.hypot(Math.max(x0 - x, x - x1, 0), Math.max(y0 - y, y - y1, 0));

/** Closest symbol of the given layers within `reach`, as { layer, index }. */
export function hit(page, layers, x, y, reach) {
  let best = null;
  for (const layer of Object.keys(DISTANCE).filter((l) => layers.includes(l))) {
    page[layer].forEach((item, index) => {
      const d = DISTANCE[layer](item, x, y);
      if (d <= reach && (!best || d < best.d - 0.01)) best = { layer, index, d };
    });
  }
  return best;
}

/** Corners of a staff that can be moved, as [end, line]. */
export const CORNERS = [
  ['left', 0],
  ['left', 4],
  ['right', 0],
  ['right', 4],
];
export const corner = (staff, [end, line]) => {
  const x = ends(staff)[end === 'left' ? 0 : 1];
  return [x, lineY(staff, line, x)];
};

/** Both ends of a curve. */
export const tips = (curve) => [curve.parts[0][0], curve.parts.at(-1).at(-1)];
/** Arch between two points, as the shape of a new curve. */
export const arch = ([ax, ay], [bx, by], s) => el('path', { d: `M${ax} ${ay}Q${(ax + bx) / 2} ${Math.min(ay, by) - Math.max(s, 0.25 * Math.abs(bx - ax))} ${bx} ${by}`, class: 'arch', 'stroke-width': 0.3 * s });

/** Marks the selected symbol. `radius`: size of the handles of a staff. */
export function drawSelection(svg, page, selection, radius) {
  const g = svg.querySelector('#selection');
  if (!g) return;
  g.replaceChildren();
  if (!selection) return;
  const item = page[selection.layer][selection.index];
  const shape = SHAPES[selection.layer](item);
  shape.classList.add('outline');
  if (selection.layer !== 'staves') {
    // A larger area is easier to grab.
    const grip = shape.cloneNode(true);
    grip.setAttribute('class', 'grip');
    grip.setAttribute('stroke-width', radius * 2);
    g.append(grip);
  }
  g.append(shape);
  const note = selection.layer === 'lyrics' && page.notes[item.note];
  if (note) g.append(el('line', { x1: item.x, y1: item.y - item.h, x2: note.x, y2: note.y + 0.6 * note.s, class: 'link' }));
  if (['curves', 'hairpins', 'octaves', 'pedallines', 'trilllines', 'endings'].includes(selection.layer)) {
    const changes = selection.layer === 'pedallines' ? item.changes.map((x) => tipOf(item, x)) : [];
    for (const [cx, cy] of selection.layer === 'curves' ? tips(item) : [item.from, item.to, ...changes]) g.append(el('circle', { cx, cy, r: radius * 0.6, class: 'handle' }));
  }
  if (selection.layer === 'staves') {
    CORNERS.forEach((c) => {
      const [cx, cy] = corner(item, c);
      g.append(el('circle', { cx, cy, r: radius * 0.7, class: 'handle' }));
    });
  }
}

/** Preview of a new or moved symbol. */
export function ghost(svg, page, layer, place) {
  const g = svg.querySelector('#ghost');
  if (!g) return;
  g.replaceChildren();
  if (!place) return;
  if (layer === 'staves') {
    const { left, right } = place;
    for (let k = 0; k < 5; k++) {
      const y = (e) => e[1] + ((e[2] - e[1]) * k) / 4;
      g.append(el('line', { x1: left[0], y1: y(left), x2: right[0], y2: y(right) }));
    }
    return;
  }
  if (layer === 'texts') {
    const { x, y, w = 60, h = 14 } = place;
    g.append(centered({ x, y, w, h }), el('text', { x, y: y + 0.6 * h, 'font-size': 1.6 * h, class: 'label' }, place.label));
    return;
  }
  if (layer === 'curves') {
    g.append(arch(place.from, place.to, place.s));
    return;
  }
  if (['hairpins', 'octaves', 'pedallines', 'trilllines', 'endings'].includes(layer)) {
    g.append(SHAPES[layer](place));
    return;
  }
  if (layer === 'lyrics') {
    const { x, y, s } = page.notes[place.note];
    g.append(SHAPES.notes({ x, y, s: 1.5 * s }));
    if (place.label) g.append(el('text', { x: place.x, y: place.y, 'font-size': 1.6 * s, class: 'label' }, place.label));
    return;
  }
  const staff = page.staves[place.staff];
  const { x, step } = place;
  const s = spacingAt(staff, x);
  const y = step === undefined ? place.y : stepY(staff, step, x);
  const shapes = {
    notes: () => SHAPES.notes({ x, y, s }),
    rests: () => centered({ x, y, w: 0.5 * s, h: s }),
    accidentals: () => centered({ x, y, w: 0.45 * s, h: 1.3 * s }),
    articulations: () => centered({ x, y, w: 0.8 * s, h: 0.5 * s }),
    fingerings: () => centered({ x, y, w: 0.4 * s, h: 0.6 * s }),
    dynamics: () => centered({ x, y, w: 1.2 * s, h: 0.9 * s }),
    chords: () => centered({ x, y, w: 1.2 * s, h: 0.9 * s }),
    directions: () => centered({ x, y, w: 1.8 * s, h: 0.9 * s }),
    jumps: () => centered({ x, y, w: 1.2 * s, h: 0.9 * s }),
    keychanges: () => centered({ x, y: centerY(staff, x), w: s, h: 2 * s }),
    changes: () => centered({ x, y: centerY(staff, x), w: s, h: 2 * s }),
    barlines: () => SHAPES.barlines({ x, y: centerY(staff, x), s }),
  };
  g.append(shapes[layer]());
  if (layer === 'notes') {
    // Ledger lines help to count the steps.
    for (let k = 6; k <= Math.abs(step); k += 2) {
      const ly = stepY(staff, Math.sign(step) * k, x);
      g.append(el('line', { x1: x - 1.1 * s, x2: x + 1.1 * s, y1: ly, y2: ly }));
    }
  }
  if (place.label) g.append(el('text', { x: x + 1.2 * s, y: y - 0.9 * s, 'font-size': 1.6 * s, class: 'label' }, place.label));
}

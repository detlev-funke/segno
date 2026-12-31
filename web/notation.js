// Draws the recognized symbols as notation in their places on the page, to compare them with the print or to replace it.
import { partsOf, printed } from './geometry.js';
import { OUTLINES } from './shapes.js';

const UNITS = 250;
const HEADS = { 1: 'whole', 2: 'half' };
/** Width of a head in staff spacings. */
const WIDTH = { whole: 1.62, half: 1.26, black: 1.26 };
/** Height of the signs for jumps in staff spacings. */
const SIGNS = { segno: 2.05, coda: 2.6 };

/** The mark of a place to breathe. It is kept with the dynamics. */
export const BREATH = ',';

/** Tip of a bracket for the pedal at `x`, where the pedal is released for a moment */
export const tipOf = (l, x) => [x, l.from[1] + ((l.to[1] - l.from[1]) * (x - l.from[0])) / (l.to[0] - l.from[0] || 1) - 1.2 * l.s];
/** Points of such a bracket, with hooks where it begins and ends */
export function bracketOf(l) {
  const foot = (x) => [x, tipOf(l, x)[1] + 1.2 * l.s];
  const tips = l.changes.flatMap((x) => [foot(x - 0.4 * l.s), tipOf(l, x), foot(x + 0.4 * l.s)]);
  return [...(l.opens ? [tipOf(l, l.from[0])] : []), l.from, ...tips, l.to, ...(l.closes ? [tipOf(l, l.to[0])] : [])];
}
/** Marks for the pedal with their shape and its size in staff spacings. They are kept with the dynamics as well. */
export const PEDALS = { 'Ped.': ['pedal', 2.05, 2.78], '*': ['release', 1.67, 1.72] };

/** Outline of a breath mark that fills its box. */
function comma({ x, y, w, h }) {
  const at = (dx, dy) => `${(x + dx * w).toFixed(1)} ${(y + dy * h).toFixed(1)}`;
  return `M${at(-0.9, -0.55)}C${at(-0.9, -1.1)} ${at(1, -1.2)} ${at(1, -0.4)}C${at(1, 0.3)} ${at(0.2, 0.8)} ${at(-0.7, 1)}C${at(0, 0.5)} ${at(0.3, 0.2)} ${at(0.25, -0.05)}C${at(-0.4, 0.15)} ${at(-0.9, -0.1)} ${at(-0.9, -0.55)}Z`;
}

/** Short text for a key signature. */
export const keySigns = (key) => (key ? `${Math.abs(key)}${key > 0 ? '♯' : '♭'}` : '♮');

/** Points of a hairpin: end of the upper line, tip, end of the lower line. */
export function wedge({ from, to, opening, opens }) {
  const [tip, open] = opens ? [from, to] : [to, from];
  return [[open[0], open[1] - opening / 2], tip, [open[0], open[1] + opening / 2]];
}

/** Articulation or fermata that fills its box. */
function articulation({ kind, x, y, w, h, above, strokes }) {
  const [l, t, r, b] = [x - w, y - h, x + w, y + h].map((v) => Number(v.toFixed(1)));
  const [tip, open] = above ? [t, b] : [b, t];
  const width = (k) => `fill="none" stroke-width="${Math.max(1, k).toFixed(1)}"`;
  const shape = {
    staccato: () => `<circle cx="${x}" cy="${y}" r="${w.toFixed(1)}">`,
    tenuto: () => `<path d="M${l} ${y}H${r}" ${width(2 * h)}>`,
    arpeggio: () => {
      // Each half wave is as long as the line is wide.
      const n = Math.max(2, Math.round(h / w));
      const step = (b - t) / n;
      const waves = Array.from({ length: n }, (_, i) => `Q${i % 2 ? l : r} ${(t + (i + 0.5) * step).toFixed(1)} ${x} ${(t + (i + 1) * step).toFixed(1)}`);
      return `<path d="M${x} ${t}${waves.join('')}" ${width(0.5 * w)}>`;
    },
    accent: () => `<path d="M${l} ${t}L${r} ${y}L${l} ${b}" ${width(0.24 * w)}>`,
    // As many strokes as were read, rising to the right
    tremolo: () => {
      const n = strokes || 3;
      const line = (2 * h) / (n + 1);
      const at = (i) => t + (i + 0.5) * line;
      return `<path d="${Array.from({ length: n }, (_, i) => `M${l} ${(at(i) + line).toFixed(1)}L${r} ${at(i).toFixed(1)}`).join('')}" ${width(0.5 * line)}>`;
    },
    bracket: () => `<path d="M${r} ${t}H${l}V${b}H${r}" ${width(0.3 * w)}>`,
    trill: () => `<text x="${x}" y="${b}" font-size="${(2.6 * h).toFixed(1)}" text-anchor="middle" font-style="italic" font-weight="700">tr`,
    marcato: () => `<path d="M${l} ${open}L${x} ${tip}L${r} ${open}" ${width(0.36 * w)}>`,
    fermata: () => `<path d="M${l} ${open}C${l} ${2 * tip - open + (open - tip) * 0.66} ${r} ${2 * tip - open + (open - tip) * 0.66} ${r} ${open}M${x - 0.14 * w} ${open - (open - tip) * 0.15}h${(0.28 * w).toFixed(1)}" ${width(0.24 * w)}>`,
  }[kind]();
  return `${shape}<title>${kind[0].toUpperCase()}${kind.slice(1)}</title></${/^<(\w+)/.exec(shape)[1]}>`;
}

/** Path of the wavy line behind a trill, with waves as long as a staff space */
export function wavesOf({ from: [x0, y0], to: [x1, y1], s }) {
  const n = Math.max(2, Math.round((2 * (x1 - x0)) / s));
  const at = (i, side) => `${(x0 + ((x1 - x0) * i) / n).toFixed(1)} ${(y0 + ((y1 - y0) * i) / n + side * 0.35 * s).toFixed(1)}`;
  const waves = Array.from({ length: n }, (_, i) => `Q${at(i + 0.5, i % 2 ? 1 : -1)} ${at(i + 1, 0)}`);
  return `M${at(0, 0)}${waves.join('')}`;
}

/** Joins the stems of each beam, by `before` and `after`. */
function join(stems) {
  // `beam` tells that a beam leads to the next note. Small notes above those of the staff mostly have beams of their own,
  // but those of an ossia share the beams of the large ones: then the tips of their stems are in line.
  stems.sort((a, b) => a.staff - b.staff || a.measure - b.measure || a.up - b.up || a.x - b.x);
  const together = (a, b) => a.staff === b.staff && a.measure === b.measure && a.up === b.up;
  const inLine = (a, b) => !a.free && !b.free && Math.abs(b.tip - a.tip) < 0.25 * (b.x - a.x) + 0.3 * a.s;
  stems.forEach((a, i) => {
    if (!a.beam) return;
    for (const next of stems.slice(i + 1)) {
      if (!together(a, next)) break;
      if (next.before || (next.size !== a.size && !inLine(a, next))) continue;
      [a.after, next.before] = [next, a];
      break;
    }
  });
  for (const first of stems.filter((a) => a.after && !a.before)) {
    const group = [];
    for (let a = first; a; a = a.after) group.push(a);
    if (group.some((a) => a.free)) straighten(group);
    else if (group.length > 2) level(group);
  }
}

/**
 * Printed beams are straight. A stem that meets a staff line or a slur behind its beam seems to be longer, so those that do not
 * end on the line of the others are corrected.
 */
function level(group) {
  const { s, up } = group[0];
  const first = group[0].x;
  let best = null;
  for (const [i, a] of group.entries()) {
    for (const b of group.slice(i + 1)) {
      const slope = (b.tip - a.tip) / Math.max(1, b.x - a.x);
      const at = (n) => a.tip + slope * (n.x - a.x);
      // Too long is more likely than too short.
      const off = (n) => (n.tip - at(n)) * (up ? -1 : 1);
      const cost = group.reduce((sum, n) => sum + Math.min(s, Math.abs(off(n))) * (off(n) > 0 ? 0.5 : 1), 0) + 0.3 * Math.abs(slope * (group.at(-1).x - first));
      if (!best || cost < best.cost) best = { cost, at };
    }
  }
  for (const n of group) if (Math.abs(n.tip - best.at(n)) > 0.15 * s) n.tip = best.at(n);
}

/** Notes that were moved or added have no printed stem: they get one that ends at a straight beam. */
function straighten(group) {
  const STEEPEST = 0.25;
  const SHORTEST = 2.5;
  const printed = group.filter((a) => !a.free);
  const [a, b] = [group[0], group.at(-1)];
  const [c, d] = printed.length > 1 ? [printed[0], printed.at(-1)] : [a, b];
  // Along the printed ends, or else along the heads
  const raw = printed.length > 1 ? (d.tip - c.tip) / (d.x - c.x || 1) : (d.near - c.near) / (d.x - c.x || 1);
  const slope = printed.length > 1 ? raw : Math.max(-STEEPEST, Math.min(STEEPEST, raw));
  const { x: start, tip } = printed[0] ?? a;
  const at = (x) => tip + slope * (x - start);
  // No stem is too short: the beam moves away from the heads.
  const out = a.up ? -1 : 1;
  const length = (n) => SHORTEST * n.s * (n.small ? 0.7 : 1);
  const missing = Math.max(0, ...group.filter((n) => n.free || !printed.length).map((n) => length(n) - out * (at(n.x) - n.near)));
  for (const n of group) if (n.free || missing) n.tip = at(n.x) + out * missing;
}

/** Outline of a slur: thin at its ends, thick in the middle. */
function crescent(points, s) {
  const n = points.length - 1;
  const side = (sign) =>
    points.map(([x, y], i) => {
      const [a, b] = [points[Math.max(0, i - 1)], points[Math.min(n, i + 1)]];
      const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
      const width = ((0.05 + 0.1 * Math.sin((Math.PI * i) / n)) * s * sign) / (Math.hypot(dx, dy) || 1);
      return `${(x - dy * width).toFixed(1)},${(y + dx * width).toFixed(1)}`;
    });
  return `<polygon points="${side(1).join(' ')} ${side(-1).reverse().join(' ')}"/>`;
}
/** Points of a curve without the small steps of the pixels it was found on. */
const smooth = (points) =>
  points.map((p, i) => {
    const reach = Math.min(4, i, points.length - 1 - i);
    const near = points.slice(i - reach, i + reach + 1);
    return [0, 1].map((k) => near.reduce((sum, q) => sum + q[k], 0) / near.length);
  });

/** Brace in front of the staves of one instrument, from `t` to `b`, ending at `x`. */
function brace(x, t, b, s) {
  const [m, h] = [(t + b) / 2, b - t];
  const half = (k) => `C${x - 1.5 * s} ${m - k * 0.36 * h} ${x + 0.5 * s} ${m - k * 0.14 * h} ${x - 1.3 * s} ${m}`;
  const back = (k) => `C${x - 0.1 * s} ${m - k * 0.12 * h} ${x - 1.9 * s} ${m - k * 0.36 * h} ${x} ${m - k * 0.5 * h}`;
  return `<path d="M${x} ${t}${half(1)}${half(-1).replace(/^C(\S+ \S+) (\S+ \S+) .*$/, `C$2 $1 ${x} ${b}`)}${back(-1).replace(/^C(\S+ \S+) (\S+ \S+) .*$/, `C$2 $1 ${x - 1.3 * s} ${m}`)}${back(1)}Z"/>`;
}

const middle = (numbers) => [...numbers].sort((a, b) => a - b)[numbers.length >> 1];
const escaped = (text) => text.replaceAll('&', '&amp;').replaceAll('<', '&lt;');

/**
 * Heights of the ledger lines up to a step. They go through the heads, which in handwriting are often not where equal
 * spaces would put them. `edge`: step and height of the outer staff line, `heads`: the same of all heads of the chord
 */
function ledgers(edge, heads, last) {
  const known = [edge, ...heads.filter(([step]) => step > edge[0]).sort((a, b) => a[0] - b[0])];
  const all = [];
  for (let step = edge[0] + 2; step <= last; step += 2) {
    const i = known.findIndex((k) => k[0] >= step);
    const [[a, from], [b, to]] = [known[i - 1], known[i]];
    all.push(from + ((to - from) * (step - a)) / (b - a));
  }
  return all;
}

/**
 * SVG markup of a page, in groups by layer. `inPlace`: words are drawn where they were printed, not beside the print, and
 * staves are joined. `tint(item)`: a color for each symbol, as the custom property `--sure`.
 */
export function notation(page, { inPlace = false, tint } = {}) {
  /** Symbol that is being drawn. */
  let own = null;
  const put = (layer, markup) => groups[layer].push(tint && own?.sure !== undefined ? `<g style="--sure:${tint(own)}">${markup}</g>` : markup);
  const spacing = (staff, x) => {
    const lines = page.staves[staff].lines;
    const at = (line) => line.reduce((a, b) => (Math.abs(b[0] - x) < Math.abs(a[0] - x) ? b : a))[1];
    return (at(lines[4]) - at(lines[0])) / 4;
  };
  const groups = { staves: [], barlines: [], signatures: [], rests: [], accidentals: [], notes: [], curves: [], dynamics: [], directions: [], articulations: [], fingerings: [], hairpins: [], octaves: [], pedallines: [], trilllines: [], repeats: [], chords: [], lyrics: [], texts: [], measures: [] };
  const glyph = (layer, name, x, y, s, title) => {
    const k = s / UNITS;
    put(layer, `<path transform="translate(${x.toFixed(1)} ${y.toFixed(1)}) scale(${k.toFixed(4)} ${(-k).toFixed(4)})" d="${OUTLINES[name]}"><title>${title}</title></path>`);
  };
  const line = (layer, x1, y1, x2, y2, width) =>
    put(layer, `<line x1="${x1.toFixed(1)}" y1="${y1.toFixed(1)}" x2="${x2.toFixed(1)}" y2="${y2.toFixed(1)}" stroke-width="${width.toFixed(1)}"/>`);
  const text = (layer, x, y, size, content, more = '') => put(layer, `<text x="${x.toFixed(1)}" y="${y.toFixed(1)}" font-size="${size.toFixed(1)}" ${more}>${content}</text>`);
  const dots = (layer, n, x, y, s) => {
    for (let i = 0; i < n; i++) put(layer, `<circle cx="${(x + i * 0.5 * s).toFixed(1)}" cy="${y.toFixed(1)}" r="${(0.2 * s).toFixed(1)}"/>`);
  };

  // The syllables that were read, below the printed ones.
  // Between the verses there is only space for small letters.
  const crowded = new Set(page.lyrics.filter((l) => l.verse > 0).map((l) => l.staff));
  // All syllables of a line have the same size.
  const sizes = new Map();
  for (const l of page.lyrics) {
    const line = `${l.staff}-${l.verse}`;
    if (inPlace && !sizes.has(line)) sizes.set(line, 2.05 * middle(page.lyrics.filter((o) => o.staff === l.staff && o.verse === l.verse).map((o) => o.h)));
  }
  for (const l of page.lyrics) {
    own = l;
    if (inPlace) {
      const size = sizes.get(`${l.staff}-${l.verse}`);
      const fit = l.added ? '' : ` textLength="${(2 * l.w).toFixed(1)}" lengthAdjust="spacingAndGlyphs"`;
      text('lyrics', l.x, l.y + 0.33 * size, size, escaped(l.text), `text-anchor="middle"${fit}`);
      if (l.number) text('lyrics', l.number.x, l.number.y + 0.33 * size, size, escaped(l.number.text), `text-anchor="middle" textLength="${(2 * l.number.w).toFixed(1)}" lengthAdjust="spacingAndGlyphs"`);
      // Hyphens where they are printed, or right behind a syllable whose hyphen was added
      const behind = [l.x + l.w + 0.25 * size, l.y + 0.105 * size];
      if (l.hyphen) for (const [x, y] of l.hyphens?.length ? l.hyphens : [behind]) text('lyrics', x, y + 0.225 * size, size, '-', 'text-anchor="middle"');
      if (l.line) line('lyrics', ...l.line, 0.06 * size);
      continue;
    }
    const content = escaped(`${l.text}${l.hyphen ? '-' : ''}`);
    const [down, size] = crowded.has(l.staff) ? [1.35, 0.9] : [2.2, 1.35];
    if (l.number) text('lyrics', l.number.x, l.y + down * l.h, size * l.h, escaped(l.number.text), 'text-anchor="middle"');
    text('lyrics', l.x, l.y + down * l.h, size * l.h, content, `text-anchor="middle"${l.written ? '' : ' class="doubtful"'}`);
  }
  // The chord symbols, above the printed ones.
  for (const c of page.chords) {
    own = c;
    if (inPlace) text('chords', c.x, c.y + c.h, 2.8 * c.h, escaped(c.text), 'text-anchor="middle" font-weight="700"');
    else text('chords', c.x, c.y - 1.25 * c.h, 2.4 * c.h, c.text, 'text-anchor="middle" font-weight="700"');
  }
  own = null;
  for (const staff of page.staves) for (const l of printed(staff)) put('staves', `<polyline points="${l.join(' ')}" stroke-width="${Math.max(1, staff.s * 0.08).toFixed(1)}"/>`);
  for (const m of page.measures) {
    const { from: [x0, a, b], to: [x1, c, d] } = m;
    put('measures', `<polygon points="${x0},${a} ${x1},${c} ${x1},${d} ${x0},${b}"><title>The note values do not fill this measure</title></polygon>`);
  }
  /** Height of a line of a staff at a place. */
  const heightOf = (staff, line, x) => page.staves[staff].lines[line].reduce((a, b) => (Math.abs(b[0] - x) < Math.abs(a[0] - x) ? b : a))[1];
  if (inPlace) {
    // The line in front of a system, and the brace of an instrument with two staves
    page.staves.forEach((staff, i) => {
      if (staff.joint === 'separate' || !page.staves[i + 1]) return;
      const x = Math.max(staff.lines[0][0][0], page.staves[i + 1].lines[4][0][0]);
      const [t, b] = [heightOf(i, 0, x), heightOf(i + 1, 4, x)];
      line('barlines', x, t, x, b, 0.13 * staff.s);
      if (staff.joint === 'part') put('barlines', brace(x - 0.5 * staff.s, t, b, staff.s));
    });
  }
  for (const b of page.barlines) {
    own = b;
    // Staves of one instrument share their barlines.
    const joined = inPlace && page.staves[b.staff].joint === 'part' && page.barlines.find((o) => o.staff === b.staff + 1 && Math.abs(o.x - b.x) < 2 * b.s);
    const bar = (dx, width = 0.16) => {
      const x = b.x + dx * b.s;
      line('barlines', x, b.y - 2 * b.s, x, b.y + 2 * b.s, width * b.s);
      if (joined) line('barlines', x, b.y + 2 * b.s, joined.x + dx * joined.s, joined.y - 2 * joined.s, width * b.s);
    };
    if (b.kind === 'single') bar(0);
    else if (b.kind === 'double') (bar(-0.25), bar(0.25));
    else (bar(b.kind === 'repeat start' ? 0.35 : -0.35), bar(b.kind === 'repeat start' ? -0.2 : 0.2, 0.45));
    for (const side of [b.kind.includes('end') && -1, b.kind.includes('start') && 1]) {
      if (side) for (const dy of [-0.5, 0.5]) put('barlines', `<circle cx="${b.x + side * 0.85 * b.s}" cy="${b.y + dy * b.s}" r="${0.2 * b.s}"/>`);
    }
  }
  /** The clef for notes without a pitch */
  const strokes = (x, y, s) => [-0.35, 0.35].forEach((dx) => line('signatures', x + dx * s, y - s, x + dx * s, y + s, 0.35 * s));
  /** The small 8 below a clef whose notes sound an octave lower. `y`: height of the line that the clef names */
  const eight = (x, y, s) => text('signatures', x - 0.2 * s, y + 3.75 * s, 1.7 * s, '8', 'text-anchor="middle" font-weight="700"');
  for (const c of page.signatures) {
    own = c;
    const s = spacing(c.staff, c.x);
    const sign = { 'Treble clef': ['clefG', 1], 'Treble clef, an octave lower': ['clefG', 1], 'Bass clef': ['clefF', -1], 'Alto clef': ['clefC', 0], 'Tenor clef': ['clefC', -1], 'Common time': ['common', 0], 'Cut time': ['cut', 0] }[c.text];
    if (c.text === 'Percussion clef') {
      strokes(c.x, c.y, s);
    } else if (sign) {
      glyph('signatures', sign[0], c.x - c.w, c.y + sign[1] * s, s, c.text);
      if (c.text.endsWith('lower')) eight(c.x, c.y + sign[1] * s, s);
    } else {
      const [over, under] = c.text.replace('Time signature ', '').split('/');
      text('signatures', c.x, c.y - 0.15 * s, 2.6 * s, over, 'text-anchor="middle" font-weight="700"');
      text('signatures', c.x, c.y + 1.85 * s, 2.6 * s, under, 'text-anchor="middle" font-weight="700"');
    }
  }
  for (const c of page.changes) {
    own = c;
    const s = spacing(c.staff, c.x);
    const [letter, printedLine, octave] = partsOf(c.clef);
    const name = { G: 'clefG', F: 'clefF', C: 'clefC' }[letter];
    if (!name) strokes(c.x, c.y, s);
    else glyph('signatures', name, c.x - c.w, c.y + (3 - printedLine) * s, 0.78 * s, 'Clef change');
    if (octave) eight(c.x, c.y + (3 - printedLine) * s, 0.78 * s);
  }
  for (const r of page.rests) {
    own = r;
    const s = spacing(r.staff, r.x);
    const width = { 1: 1.2, 2: 1.2, 4: 1.0 }[r.value] ?? 1;
    const y = r.step === undefined ? r.y : r.y;
    glyph('rests', `rest${r.value}`, r.x - (width * s) / 2, y, s, `Rest 1/${r.value}`);
    dots('rests', r.dots, ...(r.dot ?? [r.x + 0.9 * s, r.y - 0.5 * s]), s);
  }
  for (const a of page.accidentals) {
    own = a;
    glyph('accidentals', a.kind, a.x - a.w, a.y, spacing(a.staff, a.x), a.kind);
  }
  for (const d of page.dynamics) {
    own = d;
    if (d.mark === BREATH) put('dynamics', `<path d="${comma(d)}"><title>Breath mark</title></path>`);
    else if (PEDALS[d.mark]) {
      // The shape fills the box as far as its form allows.
      const [name, high, wide] = PEDALS[d.mark];
      const size = Math.min((2 * d.h) / high, (2 * d.w) / wide);
      glyph('dynamics', name, d.x - (size * wide) / 2, d.y + (size * high) / 2, size, name === 'pedal' ? 'Pedal' : 'Pedal up');
    } else if (inPlace) {
      // The box of a sign without an f has no part above the small letters.
      const [size, down] = d.mark.includes('f') ? [2.15, 0.45] : [2.9, 0.38];
      text('dynamics', d.x, d.y + down * d.h, size * d.h, d.mark, `text-anchor="middle" font-style="italic" font-weight="700" textLength="${(2 * d.w).toFixed(1)}" lengthAdjust="spacingAndGlyphs"`);
    } else text('dynamics', d.x, d.y + 0.5 * d.h, 2 * d.h, d.mark, 'text-anchor="middle" font-style="italic" font-weight="700"');
  }
  // Words lie on the printed ones: their box has letters that reach below the line or not.
  for (const d of page.directions) {
    own = d;
    if (d.framed) {
      const content = d.text.replaceAll('&', '&amp;').replaceAll('<', '&lt;');
      put('directions', `<rect x="${(d.x - d.w).toFixed(1)}" y="${(d.y - d.h).toFixed(1)}" width="${(2 * d.w).toFixed(1)}" height="${(2 * d.h).toFixed(1)}" fill="none" stroke="currentColor" stroke-width="${(0.12 * d.h).toFixed(1)}"/>`);
      text('directions', d.x, d.y + 0.45 * d.h, 1.3 * d.h, content, 'text-anchor="middle" font-weight="700"');
      continue;
    }
    const below = /[gjpqy,]/.test(d.text) ? 0.22 : 0.01;
    const size = (2 * d.h) / (0.7 + below);
    const content = d.text.replaceAll('&', '&amp;').replaceAll('<', '&lt;');
    text('directions', d.x - d.w, d.y + d.h - below * size, size, content, `textLength="${(2 * d.w).toFixed(1)}" lengthAdjust="spacingAndGlyphs" font-style="italic"`);
  }
  // Lines around the staves lie on the printed ones, whose box reaches from the baseline to the top of the capitals.
  for (const t of page.texts) {
    own = t;
    // A line can be slanted or have several fonts, so that each word has its own place, unless the text was changed.
    const all = t.text.split(' ');
    const words = t.words?.length === all.length ? t.words.map((place, i) => [...place, all[i]]) : [[t.x, t.y, t.w, t.text]];
    for (const [x, y, w, word] of words) text('texts', x - w, y + t.h, (2 * t.h) / 0.66, escaped(word), `textLength="${(2 * w).toFixed(1)}" lengthAdjust="spacingAndGlyphs"`);
  }
  for (const a of page.articulations) {
    own = a;
    put('articulations', articulation(a));
  }
  for (const l of page.trilllines) {
    own = l;
    put('trilllines', `<path d="${wavesOf(l)}" fill="none" stroke-width="${(0.2 * l.s).toFixed(1)}"><title>Trill</title></path>`);
  }
  for (const f of page.fingerings) {
    own = f;
    // Digits of the font are two thirds as high as its size.
    text('fingerings', f.x, f.y + f.h, (2 * f.h) / 0.67, f.digit, 'text-anchor="middle" font-weight="700"');
  }
  for (const k of page.keychanges) {
    own = k;
    if (!inPlace) text('signatures', k.x, k.y - k.h - 0.3 * spacing(k.staff, k.x), 1.6 * spacing(k.staff, k.x), keySigns(k.key), 'text-anchor="middle" font-weight="700"');
    else text('signatures', k.x, k.y + 0.9 * spacing(k.staff, k.x), 2.2 * spacing(k.staff, k.x), keySigns(k.key), 'text-anchor="middle" font-weight="700"');
  }
  for (const ending of page.endings) {
    own = ending;
    const { s, numbers, begins, closed, from: [x0, y0], to: [x1, y1] } = ending;
    const points = [begins && [x0, y0 + 1.5 * s], [x0, y0], [x1, y1], closed && [x1, y1 + 1.5 * s]].filter(Boolean);
    put('repeats', `<polyline points="${points.join(' ')}" stroke-width="${(0.16 * s).toFixed(1)}"/>`);
    if (numbers.length) text('repeats', x0 + (inPlace && begins ? 0.6 : 0.3) * s, y0 + (inPlace ? 1.5 : -0.4) * s, 1.5 * s, numbers.join(', '), 'font-weight="700"');
  }
  for (const j of page.jumps) {
    own = j;
    if (SIGNS[j.kind]) glyph('repeats', j.kind, j.x - j.w, j.y + j.h, (2 * j.h) / SIGNS[j.kind], j.kind);
    else text('repeats', j.x, j.y + (inPlace ? 0.8 : -1.4) * j.h, 2.4 * j.h, j.kind, 'text-anchor="middle" font-style="italic" font-weight="700"');
  }
  // Brackets for the pedal, with a tip wherever it is released for a moment
  for (const l of page.pedallines) {
    own = l;
    put('pedallines', `<polyline points="${bracketOf(l).map((p) => p.map((v) => v.toFixed(1))).join(' ')}" fill="none" stroke-width="${(0.12 * l.s).toFixed(1)}"><title>Pedal</title></polyline>`);
  }
  for (const h of page.hairpins) {
    own = h;
    put('hairpins', `<polyline points="${wedge(h).join(' ')}" stroke-width="${(0.16 * h.s).toFixed(1)}"/>`);
  }
  for (const o of page.octaves) {
    own = o;
    const [[x0, y0], [x1, y1]] = [o.from, o.to];
    const w = (0.16 * o.s).toFixed(1);
    text('octaves', x0, y0 + 0.7 * o.s, 2 * o.s, '8', 'font-weight="700"');
    put('octaves', `<polyline points="${x0 + 1.4 * o.s},${y0} ${x1},${y1}" stroke-width="${w}" stroke-dasharray="${(0.5 * o.s).toFixed(1)}"/>`);
    put('octaves', `<path d="M${x1} ${y1}v${(o.above ? 1 : -1) * o.s}" fill="none" stroke-width="${w}"/>`);
  }
  for (const c of page.curves) for (const p of c.parts) {
    own = c;
    if (inPlace && !c.dashed && p.length > 2) put('curves', crescent(smooth(p), c.s));
    else put('curves', `<polyline points="${p.join(' ')}" stroke-width="${(0.22 * c.s).toFixed(1)}"${c.dashed ? ` stroke-dasharray="${(0.6 * c.s).toFixed(1)}"` : ''}/>`);
  }
  own = null;

  for (const c of page.opencurves) put('curves', `<polyline points="${c.points.join(' ')}" stroke-width="${(0.22 * page.staves[c.staff].s).toFixed(1)}"/>`);

  // Stems, flags and beams belong to a chord, heads to each note.
  const chords = new Map();
  for (const n of page.notes) chords.set(n.chord, [...(chords.get(n.chord) ?? []), n]);
  const stems = new Map();
  for (const chord of chords.values()) {
    const n = chord[0];
    const s = n.s;
    if (n.stem && n.value > 1) {
      const up = n.stem === 'up';
      const ys = chord.map((c) => c.y);
      const [near, far] = up ? [Math.min(...ys), Math.max(...ys)] : [Math.max(...ys), Math.min(...ys)];
      const tip = n.end?.[1] ?? near + (up ? -3.5 : 3.5) * s;
      // A head on the other side of the stem says nothing about its place.
      const sides = chord.map((c) => c.x + (up ? 0.57 : -0.57) * s);
      const x = n.end ? sides.reduce((a, b) => (Math.abs(b - n.end[0]) < Math.abs(a - n.end[0]) ? b : a)) : sides[0];
      const flags = Math.max(0, Math.log2(n.value) - 2);
      stems.set(chord, { x: n.end?.[0] ?? x, foot: [x, far], near, tip, free: !n.end, up, flags, s, beam: chord.some((c) => c.beam), small: Boolean(n.grace), size: n.grace ? 1 : n.cue ? 2 : 0, staff: n.staff, measure: n.measure, own: n });
    }
  }
  const flagged = [...stems.values()].filter((a) => a.flags);
  join(flagged);
  for (const chord of chords.values()) {
    const n = chord[0];
    own = n;
    const stem = stems.get(chord);
    if (stem) {
      const { x: x1, tip, up, s } = stem;
      line('notes', ...stem.foot, x1, tip, 0.13 * s);
      if (n.grace === 'slash') {
        const y = tip + (up ? 1 : -1) * 1.2 * s;
        line('notes', x1 - 0.7 * s, y + 0.6 * s, x1 + 0.9 * s, y - 0.7 * s, 0.12 * s);
      }
    }
    for (const c of chord) {
      own = c;
      const head = HEADS[c.value] ?? 'black';
      if (c.cross) {
        const r = 0.42 * c.s;
        for (const k of [-1, 1]) line('notes', c.x - r, c.y - k * r, c.x + r, c.y + k * r, 0.12 * c.s);
        if (c.value < 4) put('notes', `<circle cx="${c.x.toFixed(1)}" cy="${c.y.toFixed(1)}" r="${(0.55 * c.s).toFixed(1)}" fill="none" stroke-width="${(0.1 * c.s).toFixed(1)}"/>`);
      } else glyph('notes', head, c.x - (WIDTH[head] * c.s) / 2, c.y, c.s, `${c.name ?? ''} 1/${c.value}${'.'.repeat(c.dots)}`);
      dots('notes', c.dots, ...(c.dot ?? [c.x + 1.1 * c.s, c.step % 2 ? c.y : c.y - 0.5 * c.s]), c.s);
      if (Math.abs(c.step) >= 6) {
        const middle = page.staves[c.staff].lines[2].reduce((a, b) => (Math.abs(b[0] - c.x) < Math.abs(a[0] - c.x) ? b : a))[1];
        const side = Math.sign(c.step);
        const edge = [4, middle - side * 2 * spacing(c.staff, c.x)];
        for (const y of ledgers(edge, chord.filter((o) => o.staff === c.staff).map((o) => [side * o.step, o.y]), side * c.step)) {
          line('notes', c.x - 0.95 * c.s, y, c.x + 0.95 * c.s, y, 0.1 * c.s);
        }
      }
    }
  }
  for (const a of flagged) {
    own = a.own;
    const other = a.after ?? a.before;
    if (!other) {
      glyph('notes', `${a.up ? 'up' : 'down'}${Math.min(32, 4 * 2 ** a.flags)}`, a.x, a.tip, a.s, `Flag 1/${4 * 2 ** a.flags}`);
      continue;
    }
    const slope = (other.tip - a.tip) / (other.x - a.x || 1);
    for (let k = 0; k < a.flags; k++) {
      // The outer edge of the first beam is at the end of the stem.
      const shift = (a.up ? 1 : -1) * (k * 0.75 + 0.22) * a.s;
      if (a.after?.flags > k) line('notes', a.x, a.tip + shift, a.after.x, a.after.tip + shift, 0.45 * a.s);
      else if (!(a.before?.flags > k)) {
        const dx = Math.sign(other.x - a.x) * 1.1 * a.s;
        line('notes', a.x, a.tip + shift, a.x + dx, a.tip + slope * dx + shift, 0.45 * a.s);
      }
    }
  }
  return Object.entries(groups)
    .map(([name, items]) => `<g data-layer="${name}">${items.join('')}</g>`)
    .join('');
}

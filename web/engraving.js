// The new engraving as something to edit: which symbol or place of the page belongs to a point of the engraving.
import { centerY, ends, nameAt, spacingAt, stepOn } from './geometry.js';
import { BREATH, PEDALS } from './notation.js';
import { arch, el } from './overlay.js';

const IDS = { notes: 'note', rests: 'rest' };
const middle = (r) => [r.left + r.width / 2, r.top + r.height / 2];
export const element = (root, layer, index) => (IDS[layer] ? root.querySelector(`#${IDS[layer]}-${index}`) : null);

/** Curve of the page that an engraved tie or slur stands for. Curves over a line break have one element in each line. */
function curveOf(page, g) {
  const [from, to] = [g.dataset.startid, g.dataset.endid].map((id) => page.notes[Number(id?.split('-')[1])]);
  if (!from || !to) return -1;
  const tie = g.classList.contains('tie');
  // A slur belongs to the whole chord.
  const same = (index, note) => (tie ? page.notes[index] === note : page.notes[index].chord === note.chord);
  return page.curves.findIndex((c) => c.tie === tie && same(c.from, from) && same(c.to, to));
}
export const curveElements = (root, page, index) => [...root.querySelectorAll('.slur, .tie')].filter((g) => curveOf(page, g) === index);

/** Syllable of the page that an engraved one stands for. */
function syllableOf(page, g) {
  const id = g.closest('.chord, .note')?.querySelector('[id^="note-"]')?.id ?? g.closest('[id^="note-"]')?.id;
  const note = page.notes[Number(id?.split('-')[1])];
  const verse = Number(g.closest('.verse')?.dataset.n ?? 1) - 1;
  return note ? page.lyrics.findIndex((l) => l.written && l.verse === verse && page.notes[l.note].chord === note.chord) : -1;
}

/** Chord symbol of the page that an engraved one stands for. In a measure, both are in the same order. */
function chordOf(root, page, g) {
  const e = g.closest('.measure');
  const [, system, index] = e.id.split('-').map(Number);
  const order = (a, b) => a.staff - b.staff || a.time - b.time;
  const text = [...e.querySelectorAll('.harm, .dir')].filter((g) => jumpOf(page, g) < 0 && directionOf(page, g) < 0);
  const shown = text.map((g) => ({ g, staff: Number(g.dataset.staff), time: Number(g.dataset.tstamp) }));
  const own = page.chords.flatMap((c, i) => (page.staves[c.staff].system === system && c.measure === index ? [{ i, staff: c.staff, time: c.onset }] : []));
  const place = shown.sort(order).findIndex((o) => o.g === g);
  return shown.length === own.length && place >= 0 ? own.sort(order)[place].i : -1;
}

/** Order of the measures of a page, as [system, index within the line]. */
const placeOf = (g) => g.closest('.measure').id.split('-').slice(1).map(Number);
/** Without the notes and dots of a speed, for which music fonts have characters of their own */
const letters = (text) => text.replace(/[\s.♩♪\u{1D15D}\u{1D15E}\p{Co}]/gu, '');

/** Sign or words that an engraved element stands for, or -1. Words have no id of their own. */
function jumpOf(page, g) {
  if (g.id.startsWith('jump-')) return Number(g.id.split('-')[1]);
  const [system, index] = placeOf(g);
  const text = letters(g.textContent);
  return page.jumps.findIndex((j) => page.staves[j.staff].system === system && j.measure === index && letters(j.kind) === text);
}

/** Tempo or expression that an engraved element stands for, or -1. Staves often have the same words in the same measure. */
function directionOf(page, g) {
  const [system, index] = placeOf(g);
  const text = letters(g.textContent);
  const same = (d) => page.staves[d.staff].system === system && d.measure === index && letters(d.text) === text;
  const own = page.directions.flatMap((d, i) => (same(d) ? [i] : []));
  const shown = [...g.closest('.measure').querySelectorAll('.dir, .tempo, .reh')].filter((o) => letters(o.textContent) === text);
  const staff = (o) => Number(o.dataset.staff);
  const place = shown.sort((a, b) => staff(a) - staff(b)).indexOf(g);
  return own.sort((a, b) => page.directions[a].staff - page.directions[b].staff || page.directions[a].x - page.directions[b].x)[place] ?? -1;
}

/** The ending of the page that an engraved bracket stands for: the one above the same measure. */
function endingOf(root, page, g) {
  const [x, y] = middle(g.getBoundingClientRect());
  const found = closest(root, page, x, y)?.measure;
  if (!found) return -1;
  return page.endings.findIndex((e) => page.staves[e.staff].system === found.system && e.measure <= found.index && found.index <= e.last);
}

/** Engraved syllable at a point, or null. */
function syllableAt(root, page, x, y, reach) {
  let best = null;
  for (const g of root.querySelectorAll('.syl')) {
    const box = g.getBoundingClientRect();
    const d = Math.hypot(Math.max(box.left - x, x - box.right, 0), Math.max(box.top - y, y - box.bottom, 0));
    if (d <= reach && (!best || d < best.d)) best = { g, d, box };
  }
  const index = best ? syllableOf(page, best.g) : -1;
  return index < 0 ? null : { layer: 'lyrics', index, box: best.box };
}

/** Middle of a notehead on the screen. */
export const headAt = (root, index) => middle(core(element(root, 'notes', index)));

/** Engraved tie or slur at a point, or null. */
function curveAt(root, page, x, y, reach) {
  let best = null;
  for (const g of root.querySelectorAll('.slur, .tie')) {
    const box = g.getBoundingClientRect();
    if (x < box.left - reach || x > box.right + reach || y < box.top - reach || y > box.bottom + reach) continue;
    for (const path of g.querySelectorAll('path')) {
      const [m, length] = [path.getScreenCTM(), path.getTotalLength()];
      for (let i = 0; i <= 60; i++) {
        const p = path.getPointAtLength((length * i) / 60).matrixTransform(m);
        // Points are up to a few pixels apart on long curves.
        const d = Math.hypot(Math.max(0, Math.abs(p.x - x) - (length * m.a) / 120), p.y - y);
        if (d <= reach && (!best || d < best.d)) best = { g, d, box };
      }
    }
  }
  const index = best ? curveOf(page, best.g) : -1;
  return index < 0 ? null : { layer: 'curves', index, box: best.box };
}

/** Box of the notehead or the rest itself, without stem and accidental. */
const core = (e) => (e.querySelector('.notehead') ?? e).getBoundingClientRect();

/** Lines of a staff of one measure on the screen: ends, height of the middle line and spacing. */
function lines(staff) {
  const all = [...staff.children].filter((c) => c.tagName === 'path').slice(0, 5);
  if (all.length < 5) return null;
  const [top, bottom] = [all[0], all[4]].map((p) => p.getBoundingClientRect());
  const [a, b] = [middle(top)[1], middle(bottom)[1]];
  return { x0: top.left, x1: top.right, y: (a + b) / 2, s: (b - a) / 4 };
}

/** Measure of the engraving with its staves: { e, system, index, staves: [{ staff, x0, x1, y, s }] }. */
function measure(page, e) {
  const [, system, index] = e.id.split('-').map(Number);
  const own = page.staves.flatMap((s, i) => (s.system === system ? [i] : []));
  const staves = [...e.querySelectorAll(':scope > .staff')].flatMap((g, i) => {
    const l = lines(g);
    return l && own[i] !== undefined ? [{ staff: own[i], ...l }] : [];
  });
  return { e, system, index, staves };
}

/** Closest staff of the engraving, or null if the point is far from all of them. */
function closest(root, page, x, y) {
  let best = null;
  for (const e of root.querySelectorAll('.measure[id^="bar-"]')) {
    const r = e.getBoundingClientRect();
    if (y < r.top - 200 || y > r.bottom + 200) continue;
    const m = measure(page, e);
    for (const l of m.staves) {
      const d = (Math.abs(y - l.y) + 2 * Math.max(l.x0 - x, x - l.x1, 0)) / l.s;
      if (d < 10 && (!best || d < best.d)) best = { d, measure: m, line: l };
    }
  }
  return best;
}

/** Pairs of places at the same time: [x on the screen, x on the page], from left to right in both. */
function anchors(root, page, m) {
  const staves = m.staves.map((l) => l.staff);
  const pairs = ['notes', 'rests'].flatMap((layer) =>
    page[layer].flatMap((item, i) => {
      if (item.measure !== m.index || !staves.includes(item.staff)) return [];
      const e = element(root, layer, i);
      return e ? [[middle(core(e))[0], item.x]] : [];
    }),
  );
  const staff = staves[0];
  const bars = page.barlines.filter((b) => b.staff === staff).map((b) => b.x).sort((a, b) => a - b);
  const [x0, x1] = ends(page.staves[staff]);
  const s = spacingAt(page.staves[staff], (x0 + x1) / 2);
  const signs = page.signatures.filter((c) => c.staff === staff).map((c) => c.x + c.w);
  const from = m.index ? bars[m.index - 1] : Math.max(x0, ...signs);
  const to = bars[m.index] ?? x1;
  const line = m.staves[0];
  const left = Math.min(...pairs.map((p) => p[0]));
  pairs.sort((a, b) => a[1] - b[1]);
  // The first measure of a line starts with clef and key.
  const start = Math.min(Math.max(line.x0, left - 4 * line.s), line.x1);
  const all = [[start, from + 0.5 * s], ...pairs, [line.x1, to - 0.6 * s]];
  const rising = [all[0]];
  for (const p of all.slice(1)) {
    const q = rising.at(-1);
    if (p[0] > q[0] + 0.5 && p[1] > q[1] + 0.5) rising.push(p);
  }
  return rising;
}

function interpolate(pairs, x) {
  if (x <= pairs[0][0] || pairs.length < 2) return pairs[0][1];
  const i = pairs.findIndex((p) => p[0] >= x);
  if (i < 0) return pairs.at(-1)[1];
  const [[a, pa], [b, pb]] = [pairs[i - 1], pairs[i]];
  return pa + ((pb - pa) * (x - a)) / (b - a);
}

/** Place on the page: { staff, x, y, step, measure }, and `line`, the staff of the engraving. */
export function placeOn(root, page, x, y) {
  const found = closest(root, page, x, y);
  if (!found) return null;
  const { measure: m, line } = found;
  const px = interpolate(anchors(root, page, m), x);
  const staff = page.staves[line.staff];
  const height = (y - line.y) / line.s;
  return { staff: line.staff, x: px, y: centerY(staff, px) + height * spacingAt(staff, px), step: stepOn(staff, Math.round(-2 * height)), measure: m.index, line };
}

/** The given staff in the measure of the engraving around a point. */
export function lineAt(root, page, staff, x, y) {
  const m = closest(root, page, x, y)?.measure;
  return m?.staves.find((l) => l.staff === staff) ?? null;
}

/** Staff whose lines are at the point, or -1. */
export function staffUnder(root, page, x, y) {
  const found = closest(root, page, x, y);
  return found && found.d < 2.6 ? found.line.staff : -1;
}

/** Symbol under the pointer as { layer, index, box }, where `box` is its place on the screen. */
export function hitEngraved(root, page, x, y, reach) {
  // Heads are close together, so the closest one counts and not the one that was painted last.
  let best = null;
  const near = root.getRootNode().elementsFromPoint(x, y).filter((n) => root.contains(n));
  const inside = near.map((n) => n.closest('.measure')).find(Boolean) ?? closest(root, page, x, y)?.measure.e;
  for (const g of inside?.querySelectorAll('[id^="note-"], [id^="rest-"]') ?? []) {
    const box = core(g);
    const d = Math.hypot(Math.max(box.left - x, x - box.right, 0), Math.max(box.top - y, y - box.bottom, 0));
    const c = Math.hypot(middle(box)[0] - x, middle(box)[1] - y);
    if (d <= reach && (!best || c < best.c)) best = { layer: g.id.startsWith('note') ? 'notes' : 'rests', index: Number(g.id.split('-')[1]), box, c };
  }
  // Marks are small and close to their note, sometimes inside of its box.
  const mark = near.map((n) => n.closest('.artic, .fermata, .arpeg, .trill, .fing')).find(Boolean);
  const waves = mark?.matches('.trill') ? parts(mark).waves : [];
  if (waves.length && x > waves[0].getBoundingClientRect().left - 1) {
    const index = spanAt(root, page, mark, page.trilllines);
    if (index >= 0) return { layer: 'trilllines', index, box: mark.getBoundingClientRect() };
  }
  if (mark && !(best && best.c < 4)) {
    const layer = mark.matches('.fing') ? 'fingerings' : 'articulations';
    const index = layer === 'fingerings' ? fingeringOf(page, mark) : articulationOf(page, mark);
    if (index >= 0) return { layer, index, box: mark.getBoundingClientRect() };
  }
  const text = syllableAt(root, page, x, y, best ? 0 : reach);
  if (text) return text;
  if (best) return best;
  const curve = curveAt(root, page, x, y, reach + 2);
  if (curve) return curve;
  // Barlines are too thin to be hit exactly.
  const bar = () =>
    [...(inside?.querySelectorAll('.barLine') ?? [])].find((b) => {
      const r = b.getBoundingClientRect();
      return x > r.left - reach - 2 && x < r.right + reach + 2 && y > r.top && y < r.bottom;
    });
  const g = near.map((n) => n.closest('[id^="note-"], [id^="rest-"], .barLine, .dynam, .breath, .pedal, .hairpin, .octave, .harm, .dir, .tempo, .reh, .repeatMark, .voltaBracket, .clef, .keySig, .meterSig')).find(Boolean) ?? bar();
  if (!g) return null;
  const box = g.getBoundingClientRect();
  if (g.id.startsWith('note-') || g.id.startsWith('rest-')) {
    return { layer: g.id.startsWith('note') ? 'notes' : 'rests', index: Number(g.id.split('-')[1]), box: core(g) };
  }
  if (g.matches('.dir, .repeatMark')) {
    const index = jumpOf(page, g);
    if (index >= 0) return { layer: 'jumps', index, box };
  }
  if (g.matches('.dir, .tempo, .reh')) {
    const index = directionOf(page, g);
    if (index >= 0) return { layer: 'directions', index, box };
  }
  if (g.matches('.voltaBracket')) {
    const index = endingOf(root, page, g);
    return index < 0 ? null : { layer: 'endings', index, box };
  }
  const found = closest(root, page, x, y);
  if (!found) return null;
  const { measure: m, line } = found;
  if (g.matches('.keySig')) {
    const index = keyChangeOf(page, m);
    if (index >= 0) return { layer: 'keychanges', index, box };
  }
  if (g.matches('.barLine')) {
    const bars = page.barlines.flatMap((b, index) => (b.staff === line.staff ? [{ x: b.x, index }] : [])).sort((a, b) => a.x - b.x);
    const own = bars[measure(page, g.closest('.measure')).index];
    return own ? { layer: 'barlines', index: own.index, box } : null;
  }
  if (g.matches('.dynam, .breath, .pedal')) {
    const index = dynamicAt(root, page, g);
    if (index >= 0) return { layer: 'dynamics', index, box };
    const line = g.matches('.pedal') ? spanAt(root, page, g, page.pedallines) : -1;
    return line < 0 ? null : { layer: 'pedallines', index: line, box };
  }
  if (g.matches('.harm, .dir')) {
    const index = chordOf(root, page, g);
    return index < 0 ? null : { layer: 'chords', index, box };
  }
  if (g.matches('.hairpin')) {
    const index = spanAt(root, page, g, page.hairpins);
    return index < 0 ? null : { layer: 'hairpins', index, box };
  }
  if (g.matches('.octave')) {
    const index = spanAt(root, page, g, page.octaves);
    return index < 0 ? null : { layer: 'octaves', index, box };
  }
  return { layer: 'staves', index: line.staff, measure: m.index, box };
}

/** The change of the key at the beginning of a measure, or -1. */
const keyChangeOf = (page, m) => page.keychanges.findIndex((k) => !k.announced && k.measure === m.index && page.staves[k.staff].system === m.system);

/** A trill has its letters and its wavy line in one element. */
function parts(g) {
  const isWave = (e) => /#E59[DE]/.test(e.getAttribute('href') ?? e.getAttribute('xlink:href'));
  const all = [...g.querySelectorAll('use')];
  return { letters: all.filter((e) => !isWave(e)), waves: all.filter(isWave) };
}

/** The articulation or fermata of the page that an engraved one stands for: the same kind at the same note or rest. */
const ARTICULATIONS = { stacc: 'staccato', ten: 'tenuto', acc: 'accent', marc: 'marcato' };
function articulationOf(page, g) {
  // Its start is a note, a rest or a whole chord.
  // An arpeggio names all notes or chords that it is in front of.
  const first = g.dataset.startid ?? g.dataset.plist?.split(' ')[0];
  const start = first ? g.closest('svg').querySelector(first) : g.closest('.note, .chord, .rest');
  const id = (start?.matches('.chord') ? start.querySelector('[id^="note-"]') : start)?.id;
  const [layer, index] = id?.split('-') ?? [];
  const kind = g.matches('.arpeg') ? (g.querySelector('use') ? 'arpeggio' : 'bracket') : g.matches('.trill') ? 'trill' : g.matches('.fermata') ? 'fermata' : ARTICULATIONS[g.dataset.artic];
  const chord = layer === 'note' && page.notes[index]?.chord;
  const own = page.articulations.flatMap((a, i) => {
    const here = layer === 'rest' ? a.rest === Number(index) : page.notes[a.note]?.chord === chord;
    return here && a.kind === kind ? [i] : [];
  });
  if (own.length < 2) return own[0] ?? -1;
  // A chord can have several brackets, each of which begins at its lowest note.
  if (kind === 'bracket') return own.find((i) => page.articulations[i].note === Number(index)) ?? own[0];
  // The same mark above and below, such as two fermatas
  const note = element(g.closest('svg'), layer === 'rest' ? 'rests' : 'notes', index);
  const above = middle(g.getBoundingClientRect())[1] < middle(core(note))[1];
  return own.find((i) => page.articulations[i].above === above) ?? own[0];
}

/** The fingering of the page that an engraved digit stands for. Those of one note are in the same order. */
function fingeringOf(page, g) {
  const same = [...g.closest('svg').querySelectorAll('.fing')].filter((f) => f.dataset.startid === g.dataset.startid);
  const note = Number(g.dataset.startid?.split('-')[1]);
  return page.fingerings.flatMap((f, i) => (f.note === note ? [i] : []))[same.indexOf(g)] ?? -1;
}

/** The hairpin, octave line or wavy line of the page that an engraved one stands for. Over a line break, it has one element in each line. */
function spanAt(root, page, g, all) {
  const r = g.getBoundingClientRect();
  // The part after a line break is not in a measure, only in the system.
  const inside = (e) => e.getBoundingClientRect().right > r.left + 1;
  const bar = g.closest('.measure') ?? [...(g.closest('.system')?.querySelectorAll('.measure[id^="bar-"]') ?? [])].find(inside);
  const m = bar && measure(page, bar);
  if (!m?.staves.length) return -1;
  // It belongs to the measure in which it starts, but can go on beyond it.
  const px = interpolate(anchors(root, page, m), r.left);
  let best = [Infinity, -1];
  all.forEach((h, i) => {
    const line = m.staves.find((l) => l.staff === h.staff);
    if (!line) return;
    const cost = Math.abs(h.from[0] - px) / h.s + 0.5 * Math.max(0, Math.abs(middle(r)[1] - line.y) / line.s - 4);
    if (cost < best[0]) best = [cost, i];
  });
  return best[1];
}

/** The dynamic mark, breath mark or pedal mark of the page that an engraved one stands for. */
export function dynamicAt(root, page, g) {
  const [x, y] = middle(g.getBoundingClientRect());
  // The part of a bracket after a line break is in none.
  const bar = g.closest('.measure');
  if (!bar) return -1;
  const m = measure(page, bar);
  if (!m.staves.length) return -1;
  const px = interpolate(anchors(root, page, m), x);
  let best = [Infinity, -1];
  page.dynamics.forEach((d, i) => {
    const line = m.staves.find((l) => l.staff === d.staff);
    if (!line || (d.mark === BREATH) !== g.matches('.breath') || Boolean(PEDALS[d.mark]) !== g.matches('.pedal')) return;
    const s = spacingAt(page.staves[d.staff], d.x);
    // Marks are moved up and down in the engraving, but stay near their staff.
    const cost = Math.abs(d.x - px) / s + 0.5 * Math.max(0, Math.abs(y - line.y) / line.s - 4);
    if (cost < best[0]) best = [cost, i];
  });
  return best[1];
}

/** Symbols of the page with their elements, to color them: [layer, index, element]. */
export function* elements(root, page) {
  for (const layer in IDS) {
    for (let i = 0; i < page[layer].length; i++) {
      const e = element(root, layer, i);
      if (e) yield [layer, i, e];
    }
  }
  for (const g of root.querySelectorAll('.slur, .tie')) {
    const i = curveOf(page, g);
    if (i >= 0) yield ['curves', i, g];
  }
  for (const g of root.querySelectorAll('.syl')) {
    const i = syllableOf(page, g);
    if (i >= 0) yield ['lyrics', i, g];
  }
  for (const g of root.querySelectorAll('.harm, .dir')) {
    const i = chordOf(root, page, g);
    if (i >= 0) yield ['chords', i, g];
  }
  for (const g of root.querySelectorAll('.dir, .repeatMark')) {
    const i = jumpOf(page, g);
    if (i >= 0) yield ['jumps', i, g];
  }
  for (const g of root.querySelectorAll('.dir, .tempo, .reh')) {
    const i = directionOf(page, g);
    if (i >= 0) yield ['directions', i, g];
  }
  for (const g of root.querySelectorAll('.voltaBracket')) {
    const i = endingOf(root, page, g);
    if (i >= 0) yield ['endings', i, g];
  }
  for (const g of root.querySelectorAll('.measure[id^="bar-"] .keySig')) {
    const [system, index] = placeOf(g);
    const i = keyChangeOf(page, { system, index });
    if (i >= 0) yield ['keychanges', i, g];
  }
  for (const g of root.querySelectorAll('.dynam, .breath, .pedal')) {
    const i = dynamicAt(root, page, g);
    if (i >= 0) yield ['dynamics', i, g];
  }
  for (const g of root.querySelectorAll('.artic, .fermata, .arpeg, .trill')) {
    const i = articulationOf(page, g);
    if (i >= 0) for (const e of g.matches('.trill') ? parts(g).letters : [g]) yield ['articulations', i, e];
  }
  for (const g of root.querySelectorAll('.fing')) {
    const i = fingeringOf(page, g);
    if (i >= 0) yield ['fingerings', i, g];
  }
  for (const g of root.querySelectorAll('.hairpin')) {
    const i = spanAt(root, page, g, page.hairpins);
    if (i >= 0) yield ['hairpins', i, g];
  }
  for (const g of root.querySelectorAll('.trill')) {
    const { waves } = parts(g);
    const i = waves.length ? spanAt(root, page, g, page.trilllines) : -1;
    if (i >= 0) for (const e of waves) yield ['trilllines', i, e];
  }
  for (const g of root.querySelectorAll('.octave')) {
    const i = spanAt(root, page, g, page.octaves);
    if (i >= 0) yield ['octaves', i, g];
  }
  for (const g of root.querySelectorAll('.pedal')) {
    const i = dynamicAt(root, page, g) < 0 ? spanAt(root, page, g, page.pedallines) : -1;
    if (i >= 0) yield ['pedallines', i, g];
  }
}

/** Preview of a new or moved symbol. x, y: point on the screen; `line`: staff of the engraving it belongs to. */
export function preview(layer, root, item) {
  root.querySelector('.preview')?.remove();
  if (!item) return;
  const { x, y, line, step, label } = item;
  const r = root.getBoundingClientRect();
  const svg = el('svg', { class: 'preview', viewBox: `0 0 ${r.width} ${r.height}` });
  if (layer === 'curves') {
    svg.append(arch([item.from[0] - r.left, item.from[1] - r.top], [item.to[0] - r.left, item.to[1] - r.top], item.s));
    root.append(svg);
    return;
  }
  if (layer === 'lyrics') {
    const [cx, cy] = [item.head[0] - r.left, item.head[1] - r.top];
    svg.append(el('ellipse', { cx, cy, rx: 1.1 * line.s, ry: 0.8 * line.s, transform: `rotate(-22 ${cx} ${cy})` }));
    if (label) svg.append(el('text', { x: x - r.left, y: y - r.top, 'font-size': Math.max(14, 1.6 * line.s), class: 'label' }, label));
    root.append(svg);
    return;
  }
  const { s } = line;
  const [cx, middleY] = [x - r.left, line.y - r.top];
  const cy = step === undefined ? y - r.top : middleY - (step * s) / 2;
  if (layer === 'barlines') svg.append(el('line', { x1: cx, x2: cx, y1: middleY - 2.2 * s, y2: middleY + 2.2 * s, 'stroke-width': 0.4 * s }));
  else if (layer === 'notes') {
    svg.append(el('ellipse', { cx, cy, rx: 0.72 * s, ry: 0.52 * s, transform: `rotate(-22 ${cx} ${cy})` }));
    for (let k = 6; k <= Math.abs(step); k += 2) {
      const ly = middleY - (Math.sign(step) * k * s) / 2;
      svg.append(el('line', { x1: cx - 1.1 * s, x2: cx + 1.1 * s, y1: ly, y2: ly }));
    }
  } else {
    const [w, h] = { rests: [0.5 * s, s], hairpins: [3 * s, 0.6 * s], octaves: [3 * s, 0.6 * s], pedallines: [3 * s, 0.6 * s], trilllines: [3 * s, 0.5 * s], endings: [5 * s, 0.6 * s], keychanges: [s, 2 * s], articulations: [0.8 * s, 0.5 * s], fingerings: [0.4 * s, 0.6 * s] }[layer] ?? [1.2 * s, 0.8 * s];
    svg.append(el('rect', { x: cx - w, y: cy - h, width: 2 * w, height: 2 * h, rx: 3 }));
  }
  if (label) svg.append(el('text', { x: cx + 1.4 * s, y: cy - s, 'font-size': Math.max(14, 1.6 * s), class: 'label' }, label));
  root.append(svg);
}

/** Marks a measure of a staff. */
export function frame(root, page, selection) {
  root.querySelector('.frame')?.remove();
  if (selection?.layer !== 'staves' || selection.measure === undefined) return;
  const g = root.querySelector(`#bar-${page.staves[selection.index].system}-${selection.measure}`);
  const l = g && measure(page, g).staves.find((l) => l.staff === selection.index);
  if (!l) return;
  const r = root.getBoundingClientRect();
  const svg = el('svg', { class: 'frame', viewBox: `0 0 ${r.width} ${r.height}` });
  svg.append(el('rect', { x: l.x0 - r.left, y: l.y - r.top - 3 * l.s, width: l.x1 - l.x0, height: 6 * l.s, rx: 4 }));
  root.append(svg);
}

/** Where a symbol of the page would be put when it is dropped on the screen. */
export const labelOf = (page, { staff, step, x }) => nameAt(page.staves[staff], step, x);

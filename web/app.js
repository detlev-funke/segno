const EXAMPLES = [
  ['rhythm-photo.jpg', 'Rhythms, simulated phone photo'],
  ['melody.png', 'Melody'],
  ['rhythm.png', 'Rhythms with rests'],
  ['lyrics.png', 'Song with lyrics'],
  ['piano.png', 'Piano with chords'],
  ['ledger.png', 'Many ledger lines'],
  ['trio.png', 'Trio with three clefs'],
];
const LAYERS = [
  ['notes', 'Notes'],
  ['values', 'Note values'],
  ['rests', 'Rests'],
  ['signatures', 'Clefs and time signature'],
  ['accidentals', 'Accidentals'],
  ['dynamics', 'Dynamics'],
  ['barlines', 'Barlines'],
  ['measures', 'Measures that do not add up'],
  ['staves', 'Staves'],
];
const VALUES = { 1: 'Whole', 2: 'Half', 4: 'Quarter', 8: 'Eighth', 16: 'Sixteenth', 32: 'Thirty-second', 64: 'Sixty-fourth' };
/** Larger images only take longer. */
const MAX_SIDE = 3500;

const $ = (id) => document.getElementById(id);
const el = (name, attributes, text) => {
  const e = document.createElementNS('http://www.w3.org/2000/svg', name);
  for (const [k, v] of Object.entries(attributes)) e.setAttribute(k, v);
  if (text !== undefined) e.textContent = text;
  return e;
};

const stored = (() => {
  try {
    return JSON.parse(localStorage.getItem('segno') ?? '{}') ?? {};
  } catch {
    return {};
  }
})();
const settings = { alpha: 60, zoom: 100, hidden: ['staves'], ...stored };
const save = () => {
  try {
    localStorage.setItem('segno', JSON.stringify(settings));
  } catch {
    // Private windows may refuse storage; the settings then last until the page is closed.
  }
};

const worker = new Worker('worker.js');
let job = 0;
let url = null;
/** Result for the current image and its engraving. */
let current = null;
let engraver = null;

function status(text, busy = false) {
  $('status').textContent = text;
  $('status').classList.toggle('busy', busy);
}

/** Shows the image and starts the recognition. */
async function open(blob) {
  const id = ++job;
  status('Reading the page…', true);
  show(null);
  $('info').replaceChildren();
  setCurrent(null);
  let bitmap;
  try {
    bitmap = await createImageBitmap(blob);
  } catch {
    if (id === job) status('This file is not an image the browser can open. Try a PNG or JPEG.');
    return;
  }
  if (id !== job) return;
  const scale = Math.min(1, MAX_SIDE / Math.max(bitmap.width, bitmap.height));
  const [width, height] = [bitmap.width, bitmap.height].map((v) => Math.max(1, Math.round(v * scale)));
  const canvas = Object.assign(document.createElement('canvas'), { width, height });
  const context = canvas.getContext('2d', { willReadFrequently: true });
  context.fillStyle = '#fff';
  context.fillRect(0, 0, width, height);
  context.drawImage(bitmap, 0, 0, width, height);
  const { data } = context.getImageData(0, 0, width, height);
  const gray = new Uint8Array(width * height);
  for (let i = 0; i < gray.length; i++) gray[i] = (data[4 * i] * 54 + data[4 * i + 1] * 183 + data[4 * i + 2] * 19) >> 8;
  if (url) URL.revokeObjectURL(url);
  url = URL.createObjectURL(blob);
  $('image').src = url;
  $('overlay').setAttribute('viewBox', `0 0 ${width} ${height}`);
  worker.postMessage({ id, gray, width, height }, [gray.buffer]);
}

worker.onerror = () => status('The recognition could not be loaded. Reload the page to try again.');
worker.onmessage = ({ data: { id, page, ms, error } }) => {
  if (id !== job) return;
  if (error) {
    status(`The recognition failed (${error}). Try another image.`);
    return;
  }
  show(page);
  setCurrent(page);
  status(
    page.staves.length
      ? `${page.notes.length} notes on ${page.staves.length} staves, read in ${(ms / 1000).toFixed(1)} s`
      : 'No staves found. The page should be upright, sharp and evenly lit.',
  );
  if (page.notes.length) hint(page);
};

/** Makes the result available for the new engraving and the download. */
function setCurrent(page) {
  current = page?.notes.length ? page : null;
  $('download').disabled = !current;
  $('engraved').replaceChildren();
  engrave();
}

function engrave() {
  const engraved = document.querySelector('[name=view]:checked').value === 'engraved';
  $('sheet').hidden = engraved;
  $('options').hidden = engraved;
  $('engraved').hidden = !engraved || !current;
  if (!engraved || !current || $('engraved').childElementCount) return;
  $('engraved').textContent = 'Engraving the notes…';
  if (!engraver) {
    const fail = (text) => ($('engraved').textContent = `The notes could not be engraved (${text}). The MusicXML file can still be downloaded.`);
    engraver = new Worker('engrave.js', { type: 'module' });
    engraver.onerror = () => fail('Verovio was not loaded');
    engraver.onmessage = ({ data: { id, svg, error } }) => {
      if (id !== job) return;
      if (error) fail(error);
      else $('engraved').innerHTML = svg;
    };
  }
  engraver.postMessage({ id: job, musicxml: current.musicxml });
}

const plural = (n, word) => `${n} ${word}${n === 1 ? '' : 's'}`;
const keyName = (key) => (key === 0 ? 'no sharps or flats' : plural(Math.abs(key), key > 0 ? 'sharp' : 'flat'));

function hint(page) {
  const facts = [page.meter && `${page.meter} time`, `key signature with ${[...new Set(page.keys)].map(keyName).join(', then ')}`];
  const text = facts.filter(Boolean).join(', ');
  $('info').replaceChildren(`${text[0].toUpperCase()}${text.slice(1)}. Select a symbol on the page to see how it was read.`);
}

/** Duration in quarters, given in 256ths of a whole note. */
const beats = (n) => `${+(n / 64).toFixed(2)} quarters`;

function describe(layer, item) {
  const value = () => `${VALUES[item.value] ?? `1/${item.value}`}${['', ', dotted', ', double dotted'][item.dots]}`;
  const place = `Staff ${item.staff + 1}${item.measure === undefined ? '' : `, measure ${item.measure + 1} of the line`}`;
  if (layer === 'notes') {
    const n = Math.abs(item.step);
    const step = n === 0 ? 'on the middle line' : `${n} ${n === 1 ? 'step' : 'steps'} ${item.step > 0 ? 'above' : 'below'} the middle line`;
    const extra = [item.accidental && `with ${item.accidental}`, item.cue && 'small print', step].filter(Boolean).join(', ');
    return [`${value()} note`, `${place}, ${extra}`];
  }
  if (layer === 'rests') return [`${value()} rest`, place];
  if (layer === 'accidentals') return [item.kind[0].toUpperCase() + item.kind.slice(1), place];
  if (layer === 'signatures') return [item.text, place];
  if (layer === 'dynamics') return [item.mark, `Dynamics, ${place.toLowerCase()}`];
  if (layer === 'measures') return [`${beats(item.sum)} instead of ${beats(item.length)}`, `${place}: a note or rest is missing, too much or has the wrong value.`];
  return [`Barline: ${item.kind}`, place];
}

function show(page) {
  const svg = $('overlay');
  svg.replaceChildren();
  for (const [name] of LAYERS) $(`n-${name}`).textContent = page && name !== 'values' ? page[name].length : '';
  if (!page) return;
  const color = (name) => `var(--${name})`;
  const box = (item, x, y, w, h) => el('rect', { x, y, width: w, height: h, rx: 3 });
  const pad = 3;
  for (const m of page.measures) m.length = page.length;
  const shapes = {
    staves: (s) => {
      const g = el('g', { fill: 'none', 'stroke-width': Math.max(1.5, s.s * 0.14) });
      g.append(...s.lines.map((l) => el('polyline', { points: l.join(' ') })));
      return g;
    },
    measures: ({ from: [x0, a, b], to: [x1, c, d] }) => el('polygon', { points: `${x0},${a} ${x1},${c} ${x1},${d} ${x0},${b}`, 'fill-opacity': 0.35 }),
    barlines: (b) => el('line', { x1: b.x, x2: b.x, y1: b.y - 2.2 * b.s, y2: b.y + 2.2 * b.s, 'stroke-width': b.s * 0.4 }),
    dynamics: (d) => box(d, d.x - d.w - pad, d.y - d.h - pad, 2 * (d.w + pad), 2 * (d.h + pad)),
    signatures: (r) => box(r, r.x - r.w - pad, r.y - r.h - pad, 2 * (r.w + pad), 2 * (r.h + pad)),
    rests: (r) => box(r, r.x - r.w - pad, r.y - r.h - pad, 2 * (r.w + pad), 2 * (r.h + pad)),
    accidentals: (a) => box(a, a.x - a.w - pad, a.y - a.above - pad, 2 * (a.w + pad), a.above + a.below + 2 * pad),
    notes: (n) => el('ellipse', { cx: n.x, cy: n.y, rx: n.s * 0.72, ry: n.s * 0.52, transform: `rotate(-22 ${n.x} ${n.y})` }),
  };
  for (const name of ['measures', 'staves', 'barlines', 'signatures', 'dynamics', 'rests', 'accidentals', 'notes']) {
    const line = name === 'staves' || name === 'barlines';
    const g = el('g', { id: `layer-${name}`, stroke: color(name), fill: line ? 'none' : color(name), 'stroke-width': 2 });
    page[name].forEach((item, i) => {
      const shape = shapes[name](item);
      if (name !== 'staves') shape.dataset.i = i;
      g.append(shape);
    });
    if (name !== 'staves') {
      g.addEventListener('click', ({ target }) => {
        if (target.dataset.i === undefined) return;
        svg.querySelectorAll('.on').forEach((e) => e.classList.remove('on'));
        target.classList.add('on');
        const [title, text] = describe(name, page[name][target.dataset.i]);
        $('info').replaceChildren(Object.assign(document.createElement('strong'), { textContent: title }), text);
      });
    }
    svg.append(g);
  }
  const values = el('g', { id: 'layer-values', fill: color('values'), 'font-weight': 700, 'text-anchor': 'middle', 'pointer-events': 'none' });
  values.style.fontFamily = 'system-ui, sans-serif';
  // Notes of a chord share one label, on the side without the stem.
  const labels = new Map();
  for (const n of page.notes) {
    const key = [n.staff, n.stem, n.value, n.dots, Math.round(n.x / n.s)].join();
    const below = n.stem !== 'down';
    const other = labels.get(key);
    if (!other || (below ? n.y > other.y : n.y < other.y)) labels.set(key, n);
  }
  for (const n of labels.values()) {
    const y = n.stem === 'down' ? n.y - 0.85 * n.s : n.y + 1.9 * n.s;
    values.append(el('text', { x: n.x, y, 'font-size': n.s * 1.35 }, n.value + '.'.repeat(n.dots)));
  }
  svg.append(values);
  apply();
}

function apply() {
  for (const [name] of LAYERS) {
    const g = $(`layer-${name}`);
    if (!g) continue;
    g.style.display = settings.hidden.includes(name) ? 'none' : '';
    g.style.opacity = name === 'values' ? Math.min(1, settings.alpha / 50) : settings.alpha / 100;
  }
  $('alphaOut').textContent = `${settings.alpha} %`;
  $('zoomOut').textContent = `${settings.zoom} %`;
  for (const id of ['sheet', 'engraved']) {
    $(id).style.width = `${settings.zoom}%`;
    $(id).style.maxWidth = settings.zoom > 100 ? 'none' : '';
  }
}

for (const [name, label] of LAYERS) {
  const row = Object.assign(document.createElement('label'), { className: 'layer' });
  row.style.setProperty('--c', `var(--${name})`);
  const input = Object.assign(document.createElement('input'), { type: 'checkbox', id: `show-${name}` });
  input.checked = !settings.hidden.includes(name);
  input.addEventListener('change', () => {
    settings.hidden = LAYERS.map((l) => l[0]).filter((l) => !$(`show-${l}`).checked);
    save();
    apply();
  });
  row.append(input, label, Object.assign(document.createElement('b'), { id: `n-${name}` }));
  $('layers').append(row);
}
for (const name of ['alpha', 'zoom']) {
  $(name).value = settings[name];
  $(name).addEventListener('input', () => {
    settings[name] = Number($(name).value);
    save();
    apply();
  });
}

document.querySelectorAll('[name=view]').forEach((input) => input.addEventListener('change', engrave));
$('download').addEventListener('click', () => {
  const link = document.createElement('a');
  link.href = URL.createObjectURL(new Blob([current.musicxml], { type: 'application/vnd.recordare.musicxml+xml' }));
  link.download = `${name || 'segno'}.musicxml`;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 10000);
});

/** Name of the open file without its extension, for the download. */
let name = '';

async function example(file) {
  const id = ++job;
  name = file.replace(/\.\w+$/, '');
  status('Loading the example…', true);
  try {
    const response = await fetch(`examples/${file}`);
    if (!response.ok) throw new Error(response.status);
    const blob = await response.blob();
    if (id === job) open(blob);
  } catch {
    if (id === job) status('The example could not be loaded. Reload the page or open your own image.');
  }
}
const own = new Option('Your image', '');
own.hidden = true;
$('example').append(own, ...EXAMPLES.map(([file, label]) => new Option(`Example: ${label}`, file)));
const load = (blob) => {
  name = (blob.name ?? '').replace(/\.\w+$/, '');
  $('example').value = '';
  open(blob);
};
$('example').addEventListener('change', () => example($('example').value));
$('file').addEventListener('change', () => {
  const [file] = $('file').files;
  $('file').value = '';
  if (file) load(file);
});
addEventListener('dragover', (e) => {
  e.preventDefault();
  $('main').classList.add('drag');
});
addEventListener('dragleave', (e) => e.relatedTarget || $('main').classList.remove('drag'));
addEventListener('drop', (e) => {
  e.preventDefault();
  $('main').classList.remove('drag');
  const [file] = e.dataTransfer.files;
  if (file) load(file);
});
addEventListener('paste', (e) => {
  const file = [...(e.clipboardData?.files ?? [])].find((f) => f.type.startsWith('image/'));
  if (file) load(file);
});

apply();
$('example').value = EXAMPLES[0][0];
example(EXAMPLES[0][0]);

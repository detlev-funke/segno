// Shows a page with the recognized symbols, and changes them by hand.
import { cropping } from './cropping.js';
import { bookOf, helper, isAddress, readPages, slotOf } from './engine.js';
import { centerY, clefAt, ends, nameAt, on, pitchName, spacingAt, staffAt, stepAt, stepOn } from './geometry.js';
import { ARTICULATIONS, inspector, keyName, piece } from './inspector.js';
import { curveElements, element, elements, frame, headAt, hitEngraved, labelOf, lineAt, placeOn, preview, staffUnder } from './engraving.js';
import { CORNERS, LAYERS, corner, draw, drawSelection, ghost, hit, shade, tips } from './overlay.js';
import { cutsOf, pagesOf, placed } from './sheets.js';

const TOOLS = [
  ['', 'Select'],
  ['notes', 'Note'],
  ['rests', 'Rest'],
  ['accidentals', 'Accidental'],
  ['curves', 'Tie or slur'],
  ['barlines', 'Barline'],
  ['dynamics', 'Dynamics, breath, pedal'],
  ['directions', 'Tempo, expression'],
  ['articulations', 'Articulation'],
  ['fingerings', 'Finger'],
  ['hairpins', 'Crescendo'],
  ['octaves', 'Octave line'],
  ['pedallines', 'Pedal bracket'],
  ['trilllines', 'Trill line'],
  ['lyrics', 'Lyrics'],
  ['chords', 'Chord symbol'],
  ['changes', 'Clef change'],
  ['keychanges', 'Key change'],
  ['endings', 'Ending 1, 2'],
  ['jumps', 'Segno, coda, D.C.'],
  ['texts', 'Title, other text'],
  ['staves', 'Staff'],
];
const HINTS = {
  notes: 'Click where the note belongs.',
  rests: 'Click where the rest belongs.',
  accidentals: 'Click to the left of the note, at its height.',
  curves: 'Click the first note, then the last one.',
  barlines: 'Click where the measure ends.',
  dynamics: 'Click where the mark belongs. Choose which one it is in the panel.',
  directions: 'Click where the words belong, then type them in the panel.',
  articulations: 'Click above or below the note. Choose which mark it is in the panel.',
  fingerings: 'Click above or below the note. Choose the finger in the panel.',
  hairpins: 'Click where the middle of the crescendo or diminuendo belongs, then drag its ends.',
  octaves: 'Click above or below the notes that sound an octave higher or lower, then drag the ends of the line.',
  pedallines: 'Click below the staff where the middle of the bracket belongs, then drag its ends.',
  trilllines: 'Click behind the letters of the trill where its wavy line belongs, then drag its ends.',
  lyrics: 'Click a note, then type its syllable.',
  chords: 'Click above the note where the chord begins, then type its name.',
  changes: 'Click where the other clef begins to apply.',
  keychanges: 'Click into the first measure in the other key.',
  endings: 'Click above the measure that is only played in some repetitions, then drag its ends.',
  jumps: 'Click where the sign or the words belong. Choose which one it is in the panel.',
  texts: 'Click where the middle of the line belongs, then type it in the panel.',
  staves: 'Drag from the left end of the top line to the right end of the bottom line.',
};
/**
 * The editor in the shadow root of the element `host`: opens pages, shows what was read on them, and lets the user correct it.
 */
export function createEditor(host, root) {
  const $ = (id) => root.getElementById(id);
  const app = $('app');
  /** Ends what listens outside of the editor. */
  const gone = new AbortController();
  const tell = (type, detail, options) => host.dispatchEvent(new CustomEvent(type, { bubbles: true, detail, ...options }));
  /** What the browser did not store: it lasts until the page is closed. */
  const unstored = new Map();
  const read = (key, fallback) => {
    try {
      return JSON.parse(unstored.get(key) ?? localStorage.getItem(key)) ?? fallback;
    } catch {
      return fallback;
    }
  };
  const write = (key, value) => {
    const text = JSON.stringify(value);
    try {
      if (host.hasAttribute('no-storage')) throw new Error('not wanted');
      localStorage.setItem(key, text);
      unstored.delete(key);
      return true;
    } catch {
      // Private windows may refuse it.
      unstored.set(key, text);
      return false;
    }
  };
  const settings = { alpha: 60, look: 'both', photo: 35, zoom: 100, sure: false, hidden: ['staves'], ...read('segno', {}) };
  const save = () => write('segno', settings);

  const image = $('image');
  const svg = $('overlay');
  /** Counts opened images; answers for earlier ones are ignored. */
  let job = 0;
  let url = null;
  let size = [1, 1];
  /** Result for the current image with all corrections, and its key in the storage. */
  let page = null;
  let key = null;
  /** Corrections in steps that are undone together. */
  let steps = [];
  let undone = [];
  /** { layer, index } and, for a staff, the measure. */
  let selection = null;
  /** Where the selected symbol has to be after the next recognition. */
  let wanted = null;
  let tool = '';
  /** The name of the new chord symbol, or new words, are typed as soon as they are there. */
  let typing = false;
  /** First note of the tie or slur that is being added. */
  let first = null;
  /** The open page as it was cut out: { canvas, gray, width, height, corners, mark, turns }. */
  let scan = null;
  /** The corners of its image are being changed. */
  let crop = null;
  /** Draws PDF pages; started with the first PDF. */
  let pdf = null;
  let engraver = null;
  /** Reads the open page. */
  const worker = helper('recognition', {
    other: recognized,
    lost: () => failed('The recognition could not be loaded. Reload the page to try again.'),
  });
  /**
   * Another worker reads the title and other text around the staves of the open page, so that it can be corrected in the
   * meantime: { reader, done: a promise that is kept in any case, ready }.
   */
  let prose = null;
  /** The recognition is running, and corrections were made in the meantime. */
  let busy = false;
  let stale = false;
  /** Name of the open file without its extension, for the download. */
  let name = '';
  /** Settings for the next new symbol: those of the last one. */
  const last = { notes: { value: 4, dots: 0 }, rests: { value: 4, dots: 0 }, accidentals: { kind: 'sharp' }, dynamics: { mark: 'mf' }, articulations: { kind: 'accent' }, fingerings: { digit: 1 }, hairpins: { opens: true }, barlines: { kind: 'single' }, lyrics: { verse: 0 }, chords: { text: 'C' }, keychanges: { key: 0 }, jumps: { kind: 'segno' }, directions: { text: 'rit.', framed: false }, texts: { text: 'Text', kind: 'other', verse: null } };

  function status(text, working = false) {
    $('status').textContent = text;
    $('status').classList.toggle('busy', working);
  }

  function failed(message) {
    status(message);
    tell('segno-error', { message });
  }

  // ---- Opening and recognizing ----

  const fingerprint = (gray, width, height) => {
    let h = 2166136261;
    for (let i = 0; i < gray.length; i += 3) h = Math.imul(h ^ gray[i], 16777619);
    return `segno:${width}x${height}:${(h >>> 0).toString(36)}`;
  };

  /** Forgets the open page and counts the new one. */
  function begin(text) {
    crop?.close();
    status(text, true);
    [page, key, steps, undone, wanted, stale, scan] = [null, null, [], [], null, false, null];
    prose?.reader?.stop();
    prose = null;
    select(null);
    setTool('');
    show();
    return ++job;
  }

  /**
   * The images of a piece: { count, load: opens one of them, parts: how many pages each of them has, 1 until it was opened,
   * at: number of the page that is shown, read: numbers of those of which the worker knows the notes with all corrections,
   * open: the image of that page, see `opened` }.
   */
  let book = null;
  /** All pages in their order, as { image, part }. */
  const listed = (own = book) => (own ? own.parts.flatMap((parts, image) => Array.from({ length: parts }, (_, part) => ({ image, part }))) : []);
  const orderOf = (own) => listed(own).map(({ image, part }) => slotOf(image, part));
  /** Index of the page that is shown */
  const shownIndex = () => Math.max(0, orderOf(book).indexOf(book?.at));

  /** Opens images or a PDF and shows the first page. `title`: name of the piece, for the download. */
  async function open(files, title) {
    name = title;
    tell('segno-open', { name });
    const id = begin(files.some(isAddress) ? 'Loading the file…' : 'Reading the page…');
    book = null;
    pages();
    try {
      const next = await bookOf(files, () => (pdf ??= helper('pdf')));
      if (id !== job) return;
      book = { ...next, parts: Array(next.count).fill(1), read: new Set(), at: 0 };
    } catch (e) {
      if (id === job) failed(e.message);
      return;
    }
    pages();
    openPage(0);
  }

  /** Shows the selection of pages if there are several. */
  function pages() {
    const count = listed().length;
    $('pdfPage').hidden = $('downloadAll').hidden = count < 2;
    $('pdfPage').replaceChildren(...Array.from({ length: count }, (_, i) => new Option(`Page ${i + 1} of ${count}`, i)));
    $('pdfPage').value = shownIndex();
    // Without anything in it, the bar would only take room.
    $('bar').hidden = count < 2 && host.hasAttribute('no-open') && !host.childElementCount;
    offerAll();
  }
  function offerAll() {
    $('downloadAll').textContent = `Download all ${listed().length} pages`;
    $('downloadAll').disabled = false;
  }
  /** Is this the first message for the worker about these pages? Then it forgets the ones before. */
  function isNew() {
    const first = !book.known;
    book.known = true;
    return first;
  }

  /** `index`: counted over all pages. Its image can turn out to have two of them. */
  async function openPage(index) {
    const { image, part } = listed()[index];
    const id = begin(listed().length > 1 ? `Reading page ${index + 1}…` : 'Reading the page…');
    book.at = slotOf(image, part);
    $('pdfPage').value = index;
    try {
      const next = await opened(book, image, worker);
      if (id !== job) return;
      const { pages: own } = (book.open = next);
      $('crop').disabled = false;
      pages();
      $('download').textContent = listed().length > 1 ? `Download page ${index + 1}` : 'Download MusicXML';
      prepare(own[Math.min(part, own.length - 1)]);
    } catch (e) {
      if (id === job) failed(e.message);
    }
  }

  const sheetsKey = (mark) => `${mark}:sheets`;
  /** Corners that apply without a choice of the user: null for what is found on the image, or none for the image as a whole. */
  const usual = () => (host.hasAttribute('no-crop') ? [] : null);

  /** Opens an image and cuts out its pages: { index, image, mark, pages }. */
  async function opened(own, index, reader) {
    if (own.open?.index === index) return own.open;
    const image = await own.load(index);
    const mark = fingerprint(image.gray, image.width, image.height);
    const found = await pagesOf(image, reader, read(sheetsKey(mark), usual()));
    image.close();
    own.parts[index] = found.length;
    return { index, image, mark, pages: found.map((page) => ({ ...page, image: index })) };
  }

  const turnKey = (mark) => `${mark}:turn`;
  /** Corrections belong to the page as it is turned. */
  const keyOf = (mark, turns) => (turns ? `${mark}:${turns}` : mark);

  /** Lets the worker open the page, upright. */
  function prepare(next) {
    scan = { ...next, mark: fingerprint(next.gray, next.width, next.height) };
    busy = true;
    const { gray, width, height, mark } = scan;
    worker.send({ id: job, gray, width, height, turn: read(turnKey(mark), null), index: book.at, clear: isNew() });
  }

  /** Shows the image, turned by quarters, and starts the recognition. */
  async function present(turns) {
    const id = job;
    const { canvas, blob, width, height, mark } = scan;
    scan.turns = turns;
    size = turns % 2 ? [height, width] : [width, height];
    let shown = turns ? null : blob;
    if (!shown) {
      const upright = Object.assign(document.createElement('canvas'), { width: size[0], height: size[1] });
      const context = upright.getContext('2d');
      context.translate(size[0] / 2, size[1] / 2);
      context.rotate((turns * Math.PI) / 2);
      context.drawImage(canvas, -width / 2, -height / 2);
      shown = await new Promise((done) => upright.toBlob(done, 'image/png'));
      if (id !== job) return;
    }
    if (url) URL.revokeObjectURL(url);
    url = URL.createObjectURL(shown);
    image.src = url;
    svg.setAttribute('viewBox', `0 0 ${size[0]} ${size[1]}`);
    key = keyOf(mark, turns);
    steps = read(key, []);
    worker.send({ id, edits: steps.flat() });
  }

  /** Turns the page clockwise by hand. */
  function turnPage() {
    if (!scan) return;
    const next = scan;
    write(turnKey(next.mark), ((next.turns ?? 0) + 1) % 4);
    begin('Turning the page…');
    book.read.delete(book.at);
    prepare(next);
  }

  /** Shows the image with the corners of its pages, so that the user can move them. */
  function cropPage() {
    const { index, image, mark, pages: own } = book.open ?? {};
    if (!image || crop) return;
    const id = job;
    const isWhole = own.length === 1 && own[0].corners.flat().join() === [0, 0, image.original[0], 0, ...image.original, 0, image.original[1]].join();
    setTool('');
    select(null);
    app.classList.add('cropping');
    app.querySelector('aside').scrollTop = 0;
    crop = cropping($, image, isWhole ? [] : own.map((page) => page.corners), {
      find: async () => (await cutsOf(image, worker, null)).flatMap((cut) => (cut.page ? [cut.page] : [])),
      isUsual: !host.hasAttribute('no-crop'),
      isChosen: read(sheetsKey(mark), null) !== null,
      done: (corners) => {
        crop = null;
        app.classList.remove('cropping');
        $('crop').focus();
        if (id !== job || corners === undefined) return;
        write(sheetsKey(mark), corners);
        // Whoever still reads the pages of this book has the wrong ones.
        const slots = [0, 1].map((part) => slotOf(index, part));
        book = { ...book, parts: [...book.parts], open: null, read: new Set([...book.read].filter((slot) => !slots.includes(slot))) };
        openPage(orderOf(book).indexOf(slots[0]));
      },
    });
  }

  /** Reads the page again with the current corrections. */
  function recognize() {
    book.read.delete(book.at);
    if (busy) {
      stale = true;
      return;
    }
    busy = true;
    $('status').classList.add('busy');
    worker.send({ id: job, edits: steps.flat() });
  }

  /** Reads the title and other text of the open page and adds them to it. */
  function readTexts() {
    const id = job;
    const own = (prose = { reader: null, ready: false, done: null });
    const run = async () => {
      const { source } = await worker.ask({ source: true });
      if (id !== job) return;
      own.reader = helper('recognition');
      const { lines } = await own.reader.ask({ prose: source }, [source.buffer]);
      if (id !== job) return;
      await worker.ask({ lines }, [lines.buffer]);
      if (id !== job) return;
      own.ready = true;
      // Nothing that is selected or being typed gets lost.
      if (!busy) wanted = remembered(selection);
      recognize();
    };
    // Without them, the notes are still there.
    own.done = run()
      .catch(() => (own.ready = true))
      .finally(() => own.reader?.stop());
  }

  /** The worker opened the page or read it. */
  function recognized(data) {
    if (data.id !== job) return;
    if (data.turns !== undefined) return present(data.turns);
    busy = false;
    if (data.error) {
      failed(`The recognition failed (${data.error}). Try another image.`);
      return;
    }
    const first = !page;
    page = placed(data.page, scan, scan.turns, scan.image);
    for (const n of page.notes) n.name = page.staves[n.staff].single ? 'without a pitch' : pitchName(n.pitch, n.alter);
    const time = first ? `, read in ${(data.ms / 1000).toFixed(1)} s` : '';
    const none = 'No staves found. The page should be sharp and evenly lit. You can also add the staves by hand.';
    const more = first && page.staves.length ? '. Reading the title and other text…' : '';
    status(page.staves.length ? `${page.notes.length} notes on ${page.staves.length} staves${time}${more}` : none);
    if (first && page.staves.length) readTexts();
    if (stale) {
      stale = false;
      recognize();
    } else {
      book.read.add(book.at);
    }
    show();
    if (!busy) tell('segno-result', { musicxml: page.musicxml, page, index: shownIndex(), count: listed().length, corrected: steps.length > 0, texts: prose?.ready ?? true });
  }

  /** Reads the pages that were not read yet, and answers the notes of all pages. */
  async function wholePiece() {
    const own = book;
    if (!own) throw new Error('No page is open.');
    const progress = () => ($('downloadAll').textContent = `Reading page ${own.read.size + 1} of ${listed(own).length}…`);
    const known = (image) => Array.from({ length: own.parts[image] }, (_, part) => slotOf(image, part)).every((slot) => own.read.has(slot));
    const missing = [...own.parts.keys()].filter((image) => !known(image));
    if (missing.length) progress();
    await readPages(worker, missing, {
      isNew,
      scans: async (image, reader) => {
        const { pages: all } = own === book ? await opened(own, image, reader) : {};
        if (own !== book) return null;
        if (all.length > 1) pages();
        progress();
        return all.flatMap(({ gray, width, height }, part) => {
          const index = slotOf(image, part);
          if (own.read.has(index)) return [];
          const mark = fingerprint(gray, width, height);
          const edits = [0, 1, 2, 3].map((turns) => read(keyOf(mark, turns), []).flat());
          return [{ index, gray, width, height, turn: read(turnKey(mark), null), edits, texts: true }];
        });
      },
      // In the meantime the page may have been opened and corrected.
      skip: (index) => own !== book || own.read.has(index),
      done: (index) => {
        if (own !== book) return;
        own.read.add(index);
        if (own.read.size < listed(own).length) progress();
      },
    });
    await prose?.done;
    const { musicxml } = own === book ? await worker.ask({ order: orderOf(own) }) : {};
    if (own !== book) throw new Error('Another file was opened.');
    return musicxml;
  }

  /** Saves the notes of all pages as one file. */
  async function downloadAll() {
    const own = book;
    const button = $('downloadAll');
    button.disabled = true;
    try {
      saveFile(await wholePiece(), '');
    } catch (e) {
      if (own === book) failed(e.message);
    }
    if (own === book) offerAll();
  }

  // ---- Corrections ----

  /** Edits that belong together, as one step to undo. `at`: where the selected symbol is afterwards. */
  function commit(edits, at = null) {
    if (!edits.length) return;
    steps.push(edits);
    undone = [];
    wanted = at;
    store();
    recognize();
    buttons();
  }

  function store() {
    if (!key) return;
    const known = read('segno-pages', []).filter((k) => k !== key);
    if (!steps.length) {
      try {
        localStorage.removeItem(key);
      } catch {
        return;
      }
    } else if (write(key, steps)) {
      known.unshift(key);
    }
    // Corrections of pages that were not opened for long make room for others.
    known.splice(40).forEach((k) => localStorage.removeItem(k));
    write('segno-pages', known);
  }

  function undo() {
    if (!steps.length) return;
    undone.push(steps.pop());
    afterwards();
  }
  function redo() {
    if (!undone.length) return;
    steps.push(undone.pop());
    afterwards();
  }
  function afterwards() {
    wanted = null;
    store();
    recognize();
    buttons();
  }
  const titles = () => ({ title: '', composer: '', lyricist: '', arranger: '', parts: [], ...steps.flat().findLast((e) => e.layer === 'titles') });

  const center = (note) => [page.notes[note].x, page.notes[note].y];
  const NEW = {
    notes: (n) => ({ on: on(page, n.staff, n.x), step: n.step, value: n.value, dots: n.dots, stem: n.stem ?? null, beam: n.beam, cue: n.cue, triplet: n.triplet ?? false, grace: n.grace ?? null }),
    rests: (r) => ({ on: on(page, r.staff, r.x), step: r.step, value: r.value, dots: r.dots, triplet: r.triplet ?? false }),
    accidentals: (a) => ({ on: on(page, a.staff, a.x), step: a.step, kind: a.kind }),
    dynamics: (d) => ({ on: on(page, d.staff, d.x), y: d.y, mark: d.mark }),
    directions: (d) => ({ on: on(page, d.staff, d.x), y: d.y, text: d.text, framed: d.framed ?? false }),
    texts: (t) => ({ on: [t.x, t.y], text: t.text, kind: t.kind, verse: t.verse ?? null }),
    articulations: (a) => ({ on: on(page, a.staff, a.x), y: a.y, kind: a.kind }),
    fingerings: (f) => ({ on: center(f.note), place: [f.x, f.y], digit: f.digit }),
    barlines: (b) => ({ on: on(page, b.staff, b.x), kind: b.kind }),
    changes: (c) => ({ on: on(page, c.staff, c.x), clef: c.clef }),
    hairpins: (h) => ({ on: on(page, h.staff, h.from[0]), opens: h.opens, from: h.from, to: h.to }),
    octaves: (o) => ({ on: on(page, o.staff, o.from[0]), above: o.above, from: o.from, to: o.to }),
    pedallines: (l) => ({ on: on(page, l.staff, l.from[0]), from: l.from, to: l.to, changes: l.changes, opens: l.opens, closes: l.closes }),
    trilllines: (l) => ({ on: on(page, l.staff, l.from[0]), from: l.from, to: l.to, opens: l.opens, closes: l.closes }),
    endings: (e) => ({ on: on(page, e.staff, (e.from[0] + e.to[0]) / 2), numbers: e.numbers, from: e.from, to: e.to, begins: e.begins, closed: e.closed }),
    jumps: (j) => ({ on: on(page, j.staff, j.x), y: j.y, kind: j.kind }),
    keychanges: (k) => ({ on: on(page, k.staff, k.x), key: k.key }),
    // The recognition knows notes by their place.
    curves: (c) => ({ tie: c.tie, dashed: c.dashed ?? false, above: c.above ?? null, from: center(c.from), to: center(c.to) }),
    lyrics: (l) => {
      const { staff, x } = page.notes[l.note] ?? l;
      return { on: on(page, staff, x), verse: l.verse, text: l.text, number: l.number?.text ?? null, hyphen: l.hyphen, held: l.held ?? null };
    },
    chords: (c) => ({ on: on(page, c.staff, c.on), place: c.added ? null : [c.x, c.y], text: c.text }),
  };
  const replace = (layer, item, changes) => ({ layer, at: [item.x, item.y], new: NEW[layer]({ ...item, ...changes }) });
  const removal = (layer, item) => ({ layer, at: [item.x, item.y], new: null });
  /** Place of a symbol, to select it again. */
  const spot = (layer, item) => {
    if (layer === 'curves') return { layer, from: center(item.from), to: center(item.to) };
    if (layer === 'lyrics') return { layer, x: item.x, staff: item.staff, verse: item.verse };
    // Its width depends on the text, but not where it belongs.
    if (layer === 'chords') return { layer, x: item.on, staff: item.staff };
    const staff = page.staves[item.staff];
    const y = item.step === undefined ? item.y : centerY(staff, item.x) - (item.step * spacingAt(staff, item.x)) / 2;
    return { layer, x: item.x, y };
  };

  /** Printed accidental of a note. */
  function signOf(note) {
    const reach = 6.5 * spacingAt(page.staves[note.staff], note.x);
    const own = page.accidentals.filter((a) => a.staff === note.staff && a.step === note.step && a.x < note.x && note.x - a.x < reach);
    return note.accidental ? own.toSorted((a, b) => b.x - a.x)[0] : undefined;
  }

  function change(changes) {
    const { layer } = selection;
    const item = page[layer][selection.index];
    const next = { ...item, ...changes };
    let edits;
    if (layer === 'notes') {
      if (changes.value) {
        next.stem = changes.value === 1 ? null : (next.stem ?? (item.step < 0 ? 'up' : 'down'));
        if (changes.value < 8) next.beam = false;
      }
      // Notes of a chord have everything in common except for their pitch.
      const shared = ['value', 'dots', 'stem', 'beam', 'cue', 'triplet', 'grace'].some((k) => k in changes);
      // Notes in normal print are never grace notes.
      if (!next.cue) next.grace = null;
      const { value, dots, stem, beam, cue, triplet, grace } = next;
      const chord = shared ? page.notes.filter((n) => n.chord === item.chord && n !== item) : [];
      edits = [replace(layer, item, next), ...chord.map((n) => replace(layer, n, { value, dots, stem, beam, cue, triplet, grace }))];
      const sign = signOf(item);
      if (sign && (next.step !== item.step || next.x !== item.x || next.staff !== item.staff)) {
        edits.push(replace('accidentals', sign, { step: next.step, staff: next.staff, x: sign.x + next.x - item.x }));
      }
      edits.push(...carried(item, next));
      last.notes = { value, dots };
    } else {
      edits = [replace(layer, item, next)];
      // Text that is not in the image, or not at this height, stands below its note.
      const note = layer === 'lyrics' && page.notes[next.note];
      if (note && (item.added || next.verse !== item.verse || note.staff !== item.staff)) Object.assign(next, { x: note.x, staff: note.staff });
      if (layer !== 'texts') for (const k in last[layer]) last[layer][k] = next[k];
    }
    commit(edits, spot(layer, next));
  }

  function remove() {
    const { layer, index } = selection;
    const item = page[layer][index];
    if (layer === 'staves') {
      const x = (ends(item)[0] + ends(item)[1]) / 2;
      commit([{ layer, at: on(page, index, x), new: null }]);
    } else {
      const sign = layer === 'notes' && signOf(item);
      // Marks that were set by hand would go to the note beside it.
      const alone = layer === 'notes' ? page.articulations.filter((a) => a.manual && a.note === index && only(item)) : [];
      const fingers = layer === 'notes' ? page.fingerings.filter((f) => f.note === index) : [];
      commit([removal(layer, item), ...alone.map((a) => removal('articulations', a)), ...fingers.map((f) => removal('fingerings', f)), ...(sign ? [removal('accidentals', sign)] : [])]);
    }
    select(null);
  }

  /** Adds a symbol. `place`: staff, x, and step or y. */
  function add(layer, place) {
    const item = { ...last[layer], ...place };
    if (layer === 'notes') {
      const s = spacingAt(page.staves[item.staff], item.x);
      const chord = page.notes.find((n) => n.staff === item.staff && Math.abs(n.x - item.x) < 0.8 * s);
      if (chord) Object.assign(item, { x: chord.x, value: chord.value, dots: chord.dots, stem: chord.stem, beam: chord.beam, cue: chord.cue, triplet: chord.triplet, grace: chord.grace });
      else Object.assign(item, { stem: item.value === 1 ? null : item.step < 0 ? 'up' : 'down', beam: false, cue: false, triplet: false, grace: null });
    }
    if (layer === 'chords') {
      // It begins with a note or rest if there is one close by.
      const s = spacingAt(page.staves[item.staff], item.x);
      const beside = [...page.notes, ...page.rests].filter((n) => n.staff === item.staff && Math.abs(n.x - item.x) < 1.5 * s);
      const near = beside.sort((a, b) => Math.abs(a.x - item.x) - Math.abs(b.x - item.x))[0];
      Object.assign(item, { on: near?.x ?? item.x, added: true });
    }
    if (layer === 'changes') {
      const staff = page.staves[item.staff];
      // Back to the treble clef of the voice, which can have a small 8
      item.clef = clefAt(staff, item.x)[0] === 'G' ? 'F4' : staff.clef[0] === 'G' ? staff.clef : 'G2';
    }
    item.y ??= centerY(page.staves[item.staff], item.x);
    if (layer === 'hairpins' || layer === 'octaves') Object.assign(item, spread(item.staff, item.x, item.y));
    if (layer === 'pedallines') Object.assign(item, pedalAt(item.staff, item.x, item.y));
    if (layer === 'trilllines') Object.assign(item, wavesAt(item.staff, item.x, item.y));
    if (layer === 'endings') Object.assign(item, bracket(item.staff, item.x, item.y));
    typing = ['chords', 'directions', 'texts'].includes(layer);
    commit([{ layer, at: null, new: NEW[layer](item) }], spot(layer, item));
  }

  /** Whether no other note belongs to the chord. */
  const only = (note) => !page.notes.some((n) => n !== note && n.chord === note.chord);
  /** Place of an articulation: at the closest note or rest, and beyond the marks that it already has on this side. */
  function beside(place, own) {
    const { staff, x } = place;
    const s = spacingAt(page.staves[staff], x);
    const all = [...page.notes, ...page.rests].filter((n) => n.staff === staff);
    if (!all.length) return null;
    const least = Math.min(...all.map((n) => Math.abs(n.x - x)));
    // Of two voices, that at its side.
    const near = all.filter((n) => Math.abs(n.x - x) < least + 0.5 * s).toSorted((a, b) => Math.abs(a.y - place.y) - Math.abs(b.y - place.y))[0];
    const marks = page.articulations.filter((a) => a !== own && a.staff === staff && Math.abs(a.x - near.x) < 0.8 * s);
    const outwards = place.y < near.y ? -1 : 1;
    let { y } = place;
    if (Math.abs(y - near.y) < s) y = near.y + 1.2 * outwards * s;
    while (marks.some((a) => Math.abs(a.y - y) < 0.9 * s)) y += 0.3 * outwards * s;
    return { ...place, x: near.x, y };
  }

  /** Place of a digit for a finger: at the closest note, and beside the marks that it already has on this side. */
  function finger(place, own) {
    const s = spacingAt(page.staves[place.staff], place.x);
    const all = page.notes.map((n, note) => ({ n, note })).filter(({ n }) => n.staff === place.staff);
    if (!all.length) return null;
    const far = ({ n }) => Math.hypot(n.x - place.x, 0.3 * (n.y - place.y));
    const { n, note } = all.reduce((a, b) => (far(b) < far(a) ? b : a));
    // One dropped right on its note goes above it.
    let y = Math.abs(place.y - n.y) < 1.1 * s && Math.abs(place.x - n.x) < s ? n.y - 1.4 * s : place.y;
    const x = Math.abs(place.x - n.x) < 0.8 * s ? n.x : place.x;
    const others = page.fingerings.filter((f) => f !== own && Math.abs(f.x - x) < 0.7 * s);
    const outwards = y < n.y ? -1 : 1;
    while (others.some((f) => Math.abs(f.y - y) < 1.1 * s)) y += 0.3 * outwards * s;
    return { ...place, note, x, y };
  }

  /** Symbols that reach from one place to another. */
  const hasEnds = (layer) => ['hairpins', 'octaves', 'pedallines', 'trilllines', 'endings'].includes(layer);
  /** An octave line above its staff means higher notes, one below it lower ones. */
  const isAbove = (staff, x, y) => y < centerY(page.staves[staff], x);
  /** Shape of a new hairpin or octave line around a point. */
  function spread(staff, x, y) {
    const s = spacingAt(page.staves[staff], x);
    return { from: [x - 3 * s, y], to: [x + 3 * s, y], opening: 1.2 * s, opens: last.hairpins.opens, above: isAbove(staff, x, y), s, y };
  }
  /** Barlines and the ends of a staff, from left to right. */
  function bounds(staff) {
    const [x0, x1] = ends(page.staves[staff]);
    const bars = page.barlines.filter((b) => b.staff === staff).map((b) => b.x);
    return [x0, ...bars, x1].sort((a, b) => a - b);
  }
  /** A new ending above the measure at a place. Its number follows that of the one before. */
  function bracket(staff, x, y) {
    const all = bounds(staff);
    const i = Math.min(Math.max(1, all.findIndex((b) => b > x)), all.length - 1);
    const [from, to] = [[all[i - 1], y], [all[i], y]];
    const before = page.endings.filter((e) => page.staves[e.staff].system <= page.staves[staff].system && (e.staff !== staff || e.to[0] < x)).at(-1);
    const near = before && page.staves[staff].system - page.staves[before.staff].system < 2 && before.numbers.at(-1) === 1;
    return { from, to, numbers: [near ? 2 : 1], begins: true, closed: true, x: (from[0] + to[0]) / 2, y, s: spacingAt(page.staves[staff], x) };
  }
  /** The ends of an ending are at barlines. */
  function snapped(item) {
    const all = bounds(item.staff);
    const [from, to] = [item.from, item.to].map(([x, y]) => [all.toSorted((a, b) => Math.abs(a - x) - Math.abs(b - x))[0], y]);
    return { ...item, from, to, x: (from[0] + to[0]) / 2 };
  }
  /** A new bracket for the pedal around a point */
  function pedalAt(staff, x, y) {
    return { ...spread(staff, x, y), changes: [], opens: true, closes: true };
  }
  /** A new wavy line around a point. Close to the letters of a trill, it begins right behind them. */
  function wavesAt(staff, x, y) {
    const line = { ...spread(staff, x, y), opens: true, closes: true };
    const { s } = line;
    const behind = (a) => a.kind === 'trill' && a.staff === staff && x > a.x && x - a.x < 8 * s && Math.abs(y - a.y) < 2 * s;
    const letters = page.articulations.filter(behind).sort((a, b) => b.x - a.x)[0];
    if (!letters) return line;
    const from = [letters.x + letters.w + 0.4 * s, letters.y];
    const to = [Math.max(x + 3 * s, from[0] + 3 * s), letters.y];
    return { ...line, from, to, x: (from[0] + to[0]) / 2, y: letters.y };
  }
  /** Hairpin, octave line, pedal bracket, wavy line or ending with one of its ends, one of its tips (2 and on), or all of it at another place. */
  function pulled(item, end, dx, dy) {
    const [from, to] = [item.from, item.to].map(([x, y], i) => (end === undefined ? [x + dx, y + dy] : i === end ? [x + dx, y] : [x, y]));
    const changes = item.changes?.map((x, i) => (end === undefined || end === i + 2 ? x + dx : x));
    return { ...item, from, to, changes, x: (from[0] + to[0]) / 2, y: (from[1] + to[1]) / 2 };
  }
  function reshape(layer, item, shape) {
    const next = layer === 'endings' ? snapped(shape) : shape;
    if (next.to[0] - next.from[0] < next.s) return;
    const above = isAbove(item.staff, next.x, next.y);
    commit([replace(layer, item, { from: next.from, to: next.to, ...(layer === 'octaves' && { above }), ...(layer === 'pedallines' && { changes: next.changes }) })], spot(layer, next));
  }

  /** Changes that put the selected symbol at another place. */
  function move({ staff, x, y, step, note, on: begin }) {
    const { layer, index } = selection;
    const item = page[layer][index];
    if (layer === 'lyrics') {
      if (page.notes[note]?.chord !== page.notes[item.note]?.chord) change({ note });
      return;
    }
    if (hasEnds(layer)) {
      reshape(layer, item, pulled(item, undefined, x - item.x, y - item.y));
      return;
    }
    if (layer === 'chords') {
      const dx = (begin ?? x) - item.on;
      if (Math.abs(dx) > 0.6 * spacingAt(page.staves[item.staff], x)) change({ on: item.on + dx, x: item.x + dx, y: y ?? item.y });
      return;
    }
    if (layer === 'texts') {
      if (Math.hypot(x - item.x, y - item.y) > 0.3 * item.h) change({ x, y });
      return;
    }
    if (layer === 'fingerings') {
      if (note !== item.note || x !== item.x || y !== item.y) change({ staff, note, x, y });
      return;
    }
    const s = spacingAt(page.staves[staff], x);
    // Small movements to the side are not meant when a symbol is moved up or down.
    const still = Math.abs(x - item.x) < 0.6 * s && !['barlines', 'changes', 'keychanges'].includes(layer);
    const changes = { staff, x: still ? item.x : x };
    if (step !== undefined) changes.step = step;
    if (['dynamics', 'directions', 'jumps', 'articulations'].includes(layer)) changes.y = y;
    if (layer === 'notes' && !still) {
      // A note that is dropped on another one with the same value joins its chord.
      const other = page.notes.find((n) => n !== item && n.chord !== item.chord && n.staff === staff && Math.abs(n.x - x) < 0.8 * s);
      if (other) changes.x = other.x;
      if (other && other.value === item.value && other.dots === item.dots) Object.assign(changes, { stem: other.stem, beam: other.beam, cue: other.cue, triplet: other.triplet, grace: other.grace });
    }
    const same = Object.keys(changes).every((k) => changes[k] === item[k]);
    if (!same) commit(moveEdits(item, { ...item, ...changes }), spot(layer, { ...item, ...changes }));
  }

  /** The symbol at its new place; the accidental of a note goes with it. */
  function moveEdits(item, next) {
    const edits = [replace(selection.layer, item, next)];
    const sign = selection.layer === 'notes' && signOf(item);
    if (sign) edits.push(replace('accidentals', sign, { step: next.step, staff: next.staff, x: sign.x + next.x - item.x }));
    if (selection.layer === 'notes') edits.push(...carried(item, next));
    return edits;
  }

  /** Ties and slurs that stay at a note when it moves. After small corrections, those in the image are found again. */
  function carried(item, next) {
    const s = spacingAt(page.staves[item.staff], item.x);
    const { x, y } = spot('notes', next);
    const far = next.staff !== item.staff || Math.hypot(x - item.x, y - item.y) > 1.2 * s;
    if (x === item.x && Math.abs(y - item.y) < 0.2 * s) return [];
    const index = page.notes.indexOf(item);
    const own = page.curves.filter((c) => (c.from === index || c.to === index) && (c.manual || far));
    // Syllables that were set by hand stay at their note as well, unless others of the chord keep them.
    const alone = only(item);
    const sung = page.lyrics.filter((l) => alone && l.manual && l.note === index);
    const lyrics = sung.map((l) => ({ ...replace('lyrics', l, {}), new: { ...NEW.lyrics(l), on: on(page, next.staff, next.x) } }));
    const curves = own.map((c) => {
      const edit = replace('curves', c, {});
      edit.new[c.from === index ? 'from' : 'to'] = [x, y];
      return edit;
    });
    const marked = page.articulations.filter((a) => alone && (a.manual || far) && a.note === index);
    const marks = marked.map((a) => replace('articulations', a, { staff: next.staff, x, y: a.y + y - item.y }));
    const shifted = page.fingerings.filter((f) => f.note === index && (f.manual || far));
    const fingers = shifted.map((f) => ({ ...removal('fingerings', f), new: { on: [x, y], place: [f.x + x - item.x, f.y + y - item.y], digit: f.digit } }));
    return [...curves, ...lyrics, ...marks, ...fingers];
  }

  /** Position of a note in reading order within its voice: line, then from left to right. */
  const inOrder = (a, b) => page.staves[a.staff].system - page.staves[b.staff].system || a.x - b.x;
  /** Same staff of the instruments, in any line. */
  const place = (note) => note.staff - page.staves.findIndex((s) => s.system === page.staves[note.staff].system);

  /** Chord after (1) or before (-1) a note, by default of the same voice, as a list of indices. */
  function chordBeside(index, direction, voice = true) {
    const note = page.notes[index];
    const own = page.notes.filter((n) => place(n) === place(note) && n.chord !== note.chord && Math.sign(inOrder(n, note)) === direction);
    const same = own.filter((n) => n.stem === note.stem);
    const next = (voice && same.length ? same : own).sort((a, b) => direction * inOrder(a, b))[0];
    return next ? page.notes.flatMap((n, i) => (n.chord === next.chord ? [i] : [])) : [];
  }

  // ---- Lyrics ----

  const field = () => $('syllable');
  const isText = (layer) => layer === 'lyrics' || layer === 'chords';
  const focusField = () => {
    field()?.focus({ preventScroll: true });
    field()?.select();
  };

  /** The syllable of a verse at a note, or else the form for a new one. */
  function singing(note, verse) {
    const index = page.lyrics.findIndex((l) => l.verse === verse && page.notes[l.note]?.chord === page.notes[note].chord);
    return index < 0 ? { layer: 'notes', index: note, syllable: verse } : { layer: 'lyrics', index };
  }
  /** Opens the syllable of a note to type it. */
  function sing(note, verse = last.lyrics.verse) {
    last.lyrics.verse = verse;
    if (settings.hidden.includes('lyrics')) $('show-lyrics').click();
    pick(singing(note, verse));
    focusField();
  }

  /** What follows the selected syllable: the next one of the text or, for a new one, the next note. */
  function syllableBeside(direction, from = selection) {
    if (from.syllable !== undefined) {
      const next = chordBeside(from.index, direction)[0];
      return next === undefined ? null : singing(next, from.syllable);
    }
    const all = page.lyrics.map((item, index) => ({ item, index }));
    all.sort(({ item: a }, { item: b }) => a.staff - b.staff || a.verse - b.verse || a.x - b.x);
    const next = all[all.findIndex((o) => o.index === from.index) + direction];
    return next ? { layer: 'lyrics', index: next.index } : null;
  }

  /** A syllable with the number of its verse, as in "1. Si", "(2.) God" and "1.–3. Du" */
  const NUMBERED = /^(?:(\(?\d+[^\s\p{L}]*)\s+(?=\S))?(.*)$/su;

  /** Saves the text of an old or a new syllable; `go`: and goes on to the next one. */
  function saveSyllable(typed, go, from) {
    const hyphen = /\S\s*[-‐‑–]$/.test(typed.trim());
    // "1. Si-": the number of the verse in front of it
    const [, number, text] = typed.trim().replace(/\s*[-‐‑–]$/, '').match(NUMBERED);
    const { index, syllable: verse } = from;
    const fresh = verse !== undefined;
    const item = fresh ? { layer: 'notes', note: index, verse, staff: page.notes[index].staff, x: page.notes[index].x } : page.lyrics[index];
    const next = go ? syllableBeside(1, from) : null;
    if (field()) field().shown = field().value;
    const edits = [];
    if (!text) edits.push(...(fresh ? [] : [removal('lyrics', item)]));
    else if (fresh) edits.push({ layer: 'lyrics', at: null, new: NEW.lyrics({ ...item, text, number: number && { text: number }, hyphen }) });
    else if (text !== item.text || (number ?? '') !== (item.number?.text ?? '') || (hyphen && !item.hyphen) || (go && !item.manual && item.sure <= DOUBTFUL)) {
      // Going on from a doubtful syllable without a change confirms it.
      edits.push(replace('lyrics', item, { text, number: number && { text: number }, hyphen: hyphen || item.hyphen }));
    }
    const after = next ?? (fresh || !text ? null : from);
    commit(edits, after ? remembered(after) : text ? spot('lyrics', item) : null);
    if (!next) return;
    select(next);
    if (busy) wanted = remembered(next);
    field()?.select();
  }

  /** Saves the text of a chord symbol; `go`: and goes on to the next one. */
  function saveChord(typed, go, { index }) {
    const [item, text] = [page.chords[index], typed.trim()];
    const next = go ? chordSymbolBeside(1, index) : null;
    if (field()) field().shown = field().value;
    if (text) last.chords.text = text;
    const confirmed = go && !item.manual && item.sure <= DOUBTFUL;
    const edits = !text ? [removal('chords', item)] : text !== item.text || confirmed ? [replace('chords', item, { text })] : [];
    commit(edits, next ? remembered(next) : text ? spot('chords', item) : null);
    if (!next) return;
    select(next);
    if (busy) wanted = remembered(next);
    field()?.select();
  }
  function chordSymbolBeside(direction, index = selection.index) {
    const next = index + direction;
    return page.chords[next] ? { layer: 'chords', index: next } : null;
  }

  /** Closest note to a place in a staff. */
  function noteNear(staff, x) {
    const own = page.notes.flatMap((n, index) => (n.staff === staff ? [[Math.abs(n.x - x), index]] : []));
    return own.sort((a, b) => a[0] - b[0])[0]?.[1];
  }

  /** Adds a tie between neighbors of the same pitch, otherwise a slur. */
  function connect(a, b) {
    const [from, to] = inOrder(page.notes[a], page.notes[b]) > 0 ? [b, a] : [a, b];
    const [m, n] = [page.notes[from], page.notes[to]];
    if (m.chord === n.chord) return;
    const tie = m.pitch === n.pitch && m.alter === n.alter && chordBeside(from, 1).includes(to);
    commit([{ layer: 'curves', at: null, new: NEW.curves({ tie, from, to }) }], spot('curves', { from, to }));
  }

  /** Moves an end of the selected curve to another note. */
  function attach(end, index) {
    const item = page.curves[selection.index];
    const next = { ...item, [end]: index };
    if (index === undefined || index === item[end] || page.notes[next.from].chord === page.notes[next.to].chord) return;
    if (inOrder(page.notes[next.from], page.notes[next.to]) < 0) change({ [end]: index });
  }

  /** What the panel can do with the selected symbol or the whole piece. */
  const act = {
    change,
    remove,
    accidental(kind) {
      const note = page.notes[selection.index];
      const sign = signOf(note);
      const x = note.x - 1.35 * spacingAt(page.staves[note.staff], note.x);
      const edits = sign ? [kind ? replace('accidentals', sign, { kind }) : removal('accidentals', sign)] : [{ layer: 'accidentals', at: null, new: NEW.accidentals({ ...note, x, kind }) }];
      commit(edits, spot('notes', note));
    },
    chord() {
      const note = page.notes[selection.index];
      const steps = page.notes.filter((n) => n.chord === note.chord).map((n) => n.step);
      const step = Math.max(...steps) + 2;
      const next = { ...note, step };
      commit([{ layer: 'notes', at: null, new: NEW.notes(next) }], spot('notes', next));
    },
    /** Between the selected note or rest and whatever follows on the staff. */
    insert(layer) {
      const item = page[selection.layer][selection.index];
      const s = spacingAt(page.staves[item.staff], item.x);
      const right = [...page.notes, ...page.rests, ...page.barlines].filter((o) => o.staff === item.staff && o.x > item.x + s);
      const next = Math.min(item.x + 5 * s, ...right.map((o) => o.x));
      const { value, dots } = item;
      last[layer] = { value, dots };
      add(layer, { staff: item.staff, x: (item.x + next) / 2, step: layer === 'notes' ? (item.accidental === undefined ? 0 : item.step) : 0 });
    },
    link() {
      const note = page.notes[selection.index];
      const next = chordBeside(selection.index, 1);
      if (next.length) connect(selection.index, next.find((i) => page.notes[i].step === note.step) ?? next[0]);
    },
    shift(end, direction) {
      const curve = page.curves[selection.index];
      const chord = chordBeside(curve[end], direction, false).sort((a, b) => page.notes[a].step - page.notes[b].step);
      attach(end, curve.above ? chord.at(-1) : chord[0]);
    },
    sing,
    syllable: saveSyllable,
    chordText: saveChord,
    step(direction) {
      const next = selection.layer === 'chords' ? chordSymbolBeside(direction) : syllableBeside(direction);
      if (next) pick(next);
    },
    /** Moves the syllable to a neighboring note. */
    sway(direction) {
      const item = page.lyrics[selection.index];
      const note = item.note === null ? noteNear(item.staff, item.x) : chordBeside(item.note, direction)[0];
      if (note !== undefined) change({ note });
    },
    clef: (clef) => commit([{ layer: 'clefs', on: here(), clef }], stay()),
    key: (value) => commit([{ layer: 'keys', on: here(), key: value }], stay()),
    lines: (single) => commit([{ layer: 'staves', at: here(), new: { ...frameOf(page.staves[selection.index]), single } }], stay()),
    joint: (joint) => commit([{ layer: 'joints', on: here(), joint }], stay()),
    /** The clef of the selected staff for the same place in all systems, and the key for all of them. */
    everywhere(clef, value) {
      const first = (system) => page.staves.findIndex((s) => s.system === system);
      const own = selection.index - first(page.staves[selection.index].system);
      const edits = [];
      page.staves.forEach((s, i) => {
        if (i === first(s.system)) edits.push({ layer: 'keys', on: here(i), key: value });
        if (i - first(s.system) === own) edits.push({ layer: 'clefs', on: here(i), clef });
      });
      commit(edits, stay());
    },
    meter: (meter) => commit([{ layer: 'meter', meter }]),
    titles: (changes) => commit([{ layer: 'titles', ...texts(titles()), ...changes }]),
  };
  const texts = ({ title, composer, lyricist, arranger, parts }) => ({ title, composer, lyricist, arranger, parts });
  /** Point in the middle of a staff, by default of the selected one. */
  const here = (index = selection.index) => {
    const [x0, x1] = ends(page.staves[index]);
    return on(page, index, (x0 + x1) / 2);
  };
  const stay = () => ({ layer: 'staves', x: here()[0], y: here()[1], measure: selection.measure });

  /** Where a selected symbol is found again after the next recognition. */
  function remembered(next) {
    if (!next || next.layer === 'signatures') return null;
    const item = page[next.layer][next.index];
    if (next.layer === 'staves') {
      const [x, y] = here(next.index);
      return { layer: 'staves', x, y, measure: next.measure };
    }
    return { ...spot(next.layer, item), syllable: next.syllable };
  }

  /** Selects the symbol at the wanted place. */
  function reselect() {
    const w = wanted;
    find(w);
    // More corrections are being applied already.
    wanted = busy ? w : null;
    if (typing && !busy) {
      typing = false;
      if (['chords', 'directions', 'texts'].includes(selection?.layer)) focusField();
    }
  }
  function find(w) {
    if (!w) {
      select(null);
      return;
    }
    if (w.layer === 'staves') {
      const index = staffAt(page, w.x, w.y, 3);
      select(index < 0 ? null : { layer: 'staves', index, measure: w.measure });
      return;
    }
    if (w.layer === 'curves') {
      const far = ([x, y], n) => Math.hypot(page.notes[n].x - x, page.notes[n].y - y);
      const all = page.curves.map((c, index) => [far(w.from, c.from) + far(w.to, c.to), index]).sort((a, b) => a[0] - b[0]);
      select(all.length && all[0][0] < 2 * page.curves[all[0][1]].s ? { layer: 'curves', index: all[0][1] } : null);
      return;
    }
    let best = [Infinity, null];
    page[w.layer].forEach((item, index) => {
      if (w.staff !== undefined && (item.staff !== w.staff || item.verse !== w.verse)) return;
      const d = w.staff !== undefined ? Math.abs((item.on ?? item.x) - w.x) : Math.hypot(item.x - w.x, item.y - w.y);
      if (d < best[0]) best = [d, index];
    });
    const found = page[w.layer][best[1]];
    const near = found && best[0] < (w.layer === 'texts' ? 2 * found.h : 2 * spacingAt(page.staves[found.staff], w.x));
    if (near && w.syllable !== undefined) select(singing(best[1], w.syllable));
    else select(near ? { layer: w.layer, index: best[1] } : null);
  }

  // ---- Showing ----

  function show() {
    draw(svg, page);
    for (const [layer] of LAYERS) $(`n-${layer}`).textContent = page && layer !== 'values' ? page[layer].length : '';
    $('tools').hidden = !page;
    if (page) reselect();
    buttons();
    engrave();
    apply();
  }

  function buttons() {
    $('download').disabled = $('done').disabled = !page?.notes.length;
    $('crop').disabled = !book?.open;
    $('undo').disabled = !steps.length;
    $('redo').disabled = !undone.length;
    $('reset').hidden = !steps.length;
    $('history').hidden = !page;
    $('saved').textContent = steps.length ? `${steps.length} ${steps.length === 1 ? 'correction' : 'corrections'}, saved in this browser` : '';
    $('problem').hidden = !page?.measures.length;
    if (page) $('problem').textContent = `Next measure that does not add up (${page.measures.length})`;
    const n = page ? doubtful().length : 0;
    $('doubtful').textContent = n ? `Next doubtful symbol (${n})` : 'No doubtful symbols';
    $('doubtful').disabled = !n;
  }

  /** Size of a CSS pixel on the page. */
  const pixel = () => size[0] / (svg.getBoundingClientRect().width || size[0]);

  function select(next) {
    selection = next;
    drawSelection(svg, page, selection, 11 * pixel());
    fill(!page ? [] : selection ? inspector(page, selection, act) : piece(page, titles(), act));
    app.classList.toggle('selected', Boolean(selection));
    markEngraved();
    original();
  }

  /** Shows the form in the panel. The text field stays while the user types, so that no key and no keyboard gets lost. */
  function fill(form) {
    const info = $('info');
    const old = field();
    const row = form.find((e) => e.querySelector?.('#syllable'));
    if (!old || !row || root.activeElement !== old) {
      info.replaceChildren(...form);
      return;
    }
    const own = old.closest('.field');
    [...info.children].forEach((e) => e !== own && e.remove());
    own.before(...form.slice(0, form.indexOf(row)));
    own.after(...form.slice(form.indexOf(row) + 1));
    const fresh = row.querySelector('#syllable');
    if (old.value === old.shown) old.value = fresh.shown;
    Object.assign(old, { shown: fresh.shown, save: fresh.save });
  }

  /** Selects what the user pointed at, and scrolls the panel to it. */
  function pick(next) {
    select(next);
    // The result that is still to come must not go back to the symbol before.
    if (busy) wanted = remembered(next);
    if (!next) return;
    if (isText(next.layer) && matchMedia('(pointer: fine)').matches) focusField();
    const panel = root.querySelector('aside');
    const [top, bounds] = [$('info').getBoundingClientRect().top, panel.getBoundingClientRect()];
    if (top < bounds.top || top > bounds.bottom - 120) panel.scrollTop += top - bounds.top;
  }

  function setTool(next) {
    tool = next;
    first = null;
    svg.dataset.tool = tool;
    $('engraved').dataset.tool = tool;
    preview('', $('engraved'), null);
    ghost(svg, page, '', null);
    root.querySelectorAll('[name=tool]').forEach((r) => (r.checked = r.value === tool));
    $('toolHint').textContent = HINTS[tool] ?? '';
    // What is being added has to be visible.
    if (tool && settings.hidden.includes(tool)) {
      $(`show-${tool}`).click();
    }
  }

  function apply() {
    for (const [layer] of LAYERS) {
      const g = $(`layer-${layer}`);
      if (!g) continue;
      g.style.display = settings.hidden.includes(layer) ? 'none' : '';
      g.style.opacity = layer === 'values' ? Math.min(1, settings.alpha / 50) : settings.alpha / 100;
    }
    // Two layers of marks can share a group of the new notes. Their staves are always there, or the notes would have no place.
    const groups = { repeats: ['endings', 'jumps'], signatures: ['signatures', 'changes', 'keychanges'], staves: [] };
    for (const g of $('overlay').querySelectorAll('#notation>g')) {
      const layers = groups[g.dataset.layer] ?? [g.dataset.layer];
      g.style.display = layers.length && layers.every((l) => settings.hidden.includes(l)) ? 'none' : '';
    }
    app.dataset.look = look();
    image.style.opacity = { both: settings.photo / 100, notes: 0 }[look()] ?? 1;
    $('fade').hidden = look() !== 'both';
    $('strength').hidden = look() !== 'image';
    $('photoOut').textContent = `${settings.photo} %`;
    $('alphaOut').textContent = `${settings.alpha} %`;
    $('zoomOut').textContent = `${settings.zoom} %`;
    for (const id of ['sheet', 'engraved']) {
      $(id).style.width = `${settings.zoom}%`;
      $(id).style.maxWidth = settings.zoom > 100 ? 'none' : '';
    }
    app.classList.toggle('sure', settings.sure);
    $('sureInfo').hidden = !settings.sure;
    if (page) drawSelection(svg, page, selection, 11 * pixel());
    if (page && isEngraved() && $('engraved').xml === page.musicxml) frame($('engraved'), page, selection);
  }

  /** View of the page: `image` with marks on it, `both` or only the `notes` in their places, or `engraved` with a layout of its own. */
  const look = () => root.querySelector('[name=view]:checked').value;
  const isEngraved = () => look() === 'engraved';

  /** Shows either the image or the new engraving of the current result. */
  function engrave() {
    const engraved = isEngraved();
    const target = $('engraved');
    $('sheet').hidden = engraved;
    $('options').hidden = engraved;
    // Staves, clefs and printed accidentals belong to the page; accidentals of a note are changed in the panel.
    for (const layer of ['staves', 'accidentals', 'changes', 'texts']) root.querySelector(`[name=tool][value=${layer}]`).parentElement.hidden = engraved;
    target.hidden = !engraved || !page?.notes.length;
    if (!page?.notes.length) target.replaceChildren();
    if (!engraved || !page?.notes.length || target.xml === page.musicxml) return;
    if (!target.childElementCount) target.textContent = 'Engraving the notes…';
    const xml = page.musicxml;
    if (!engraver) {
      const fail = (text) => (target.textContent = `The notes could not be engraved (${text}). The MusicXML file can still be downloaded.`);
      const other = (data) => {
        if (data.id !== job || data.xml !== page?.musicxml) return;
        if (data.error) {
          fail(data.error);
          return;
        }
        drag = null;
        target.innerHTML = data.svg;
        target.xml = data.xml;
        grade();
        markEngraved();
      };
      engraver = helper('engraving', { other, lost: fail });
    }
    engraver.send({ id: job, musicxml: xml });
  }

  /** Prepares the colors of the confidence in the new engraving. */
  function grade() {
    for (const [layer, i, e] of elements($('engraved'), page)) {
      e.classList.add('graded');
      e.style.setProperty('--sure', shade(page[layer][i].sure));
    }
  }

  /** Marks the selected symbol and the notes of doubtful measures in the new engraving. */
  function markEngraved() {
    const target = $('engraved');
    if (!page || target.hidden || target.xml !== page.musicxml) return;
    target.querySelectorAll('.on, .doubt').forEach((e) => e.classList.remove('on', 'doubt'));
    for (const layer of ['notes', 'rests']) {
      page[layer].forEach((item, i) => {
        const doubt = page.measures.some((m) => m.staff === item.staff && m.measure === item.measure);
        if (doubt) element(target, layer, i)?.classList.add('doubt');
      });
    }
    frame(target, page, selection);
    if (selection) element(target, selection.layer, selection.index)?.classList.add('on');
    if (selection?.layer === 'curves') curveElements(target, page, selection.index).forEach((e) => e.classList.add('on'));
    if (['dynamics', 'directions', 'articulations', 'fingerings', 'hairpins', 'octaves', 'pedallines', 'trilllines', 'lyrics', 'chords', 'endings', 'jumps', 'keychanges'].includes(selection?.layer)) {
      for (const [layer, i, e] of elements(target, page)) if (layer === selection.layer && i === selection.index) e.classList.add('on');
    }
    if (selection?.layer === 'barlines') {
      const bar = page.barlines[selection.index];
      const index = page.barlines.filter((b) => b.staff === bar.staff && b.x < bar.x).length;
      target.querySelector(`#bar-${page.staves[bar.staff].system}-${index} .barLine`)?.classList.add('on');
    }
  }

  /** Middle of the selected measure, or of the whole staff. */
  function middleOf({ index, measure }) {
    if (measure === undefined) return here(index);
    const [x0, x1] = ends(page.staves[index]);
    const bars = page.barlines.filter((b) => b.staff === index).map((b) => b.x).sort((a, b) => a - b);
    return on(page, index, ((bars[measure - 1] ?? x0) + (bars[measure] ?? x1)) / 2);
  }

  /** Part of the image around the selected symbol, for comparison with the new engraving. */
  function original() {
    const canvas = $('original');
    canvas.hidden = !selection || !['engraved', 'notes'].includes(look()) || !image.naturalWidth;
    if (canvas.hidden) return;
    const item = page[selection.layer][selection.index];
    const [x, y] = selection.layer === 'staves' ? middleOf(selection) : [item.x, item.y];
    const s = spacingAt(page.staves[item.staff ?? selection.index], x);
    const [w, h] = [22 * s, 13 * s];
    const scale = image.naturalWidth / size[0];
    const context = canvas.getContext('2d');
    context.fillStyle = '#fff';
    context.fillRect(0, 0, canvas.width, canvas.height);
    context.drawImage(image, (x - w / 2) * scale, (y - h / 2) * scale, w * scale, h * scale, 0, 0, canvas.width, canvas.height);
    const k = canvas.width / w;
    context.strokeStyle = '#d8432b';
    context.lineWidth = 4;
    context.beginPath();
    context.ellipse(canvas.width / 2, canvas.height / 2, 1.3 * s * k, 1.3 * s * k, 0, 0, 7);
    context.stroke();
  }

  /** Scrolls a place on the page into view. */
  function reveal(x, y) {
    const main = $('main');
    const [m, s] = [main.getBoundingClientRect(), $('sheet').getBoundingClientRect()];
    main.scrollBy({ left: s.left + x / pixel() - m.left - m.width / 2, top: s.top + y / pixel() - m.top - m.height / 2, behavior: 'smooth' });
  }

  function nextProblem() {
    const all = page.measures;
    const current = all.findIndex((m) => selection?.layer === 'staves' && m.staff === selection.index && m.measure === selection.measure);
    const m = all[(current + 1) % all.length];
    pick({ layer: 'staves', index: m.staff, measure: m.measure });
    if (isEngraved()) {
      $('engraved').querySelector('.doubt')?.scrollIntoView({ block: 'center' });
      const i = page.notes.findIndex((n) => n.staff === m.staff && n.measure === m.measure);
      $('engraved').querySelector(`#note-${i}`)?.scrollIntoView({ block: 'center', inline: 'center', behavior: 'smooth' });
    } else {
      reveal((m.from[0] + m.to[0]) / 2, m.from[1]);
    }
  }

  const DOUBTFUL = 50;
  /** Symbols that should be checked, the least certain first. */
  function doubtful() {
    const layers = ['notes', 'rests', 'accidentals', 'curves', 'dynamics', 'directions', 'articulations', 'fingerings', 'hairpins', 'octaves', 'pedallines', 'trilllines', 'barlines', 'changes', 'keychanges', 'endings', 'jumps', 'lyrics', 'chords', 'texts'];
    const all = layers.flatMap((layer) => page[layer].map((item, index) => ({ layer, index, item })));
    const found = all.filter(({ layer, item }) => item.sure <= DOUBTFUL && !(isEngraved() && ['accidentals', 'changes', 'texts'].includes(layer)));
    return found.sort((a, b) => a.item.sure - b.item.sure || a.item.staff - b.item.staff || a.item.x - b.item.x);
  }
  function nextDoubtful() {
    const all = doubtful();
    const current = all.findIndex((o) => o.layer === selection?.layer && o.index === selection.index);
    const { layer, index, item } = all[(current + 1) % all.length];
    pick({ layer, index });
    const engraved = $('engraved').querySelector('.on') ?? element($('engraved'), 'notes', item.note);
    if (isEngraved()) engraved?.scrollIntoView({ block: 'center', inline: 'center', behavior: 'smooth' });
    else reveal(item.x, item.y);
  }

  // ---- Pointer on the image ----

  /** Gesture that has started: where, on what, and how it moved. */
  let drag = null;

  const point = (e) => {
    const r = svg.getBoundingClientRect();
    return [((e.clientX - r.left) * size[0]) / r.width, ((e.clientY - r.top) * size[1]) / r.height];
  };
  const reach = (e) => (e.pointerType === 'mouse' ? 6 : 16) * pixel();
  const visible = () => LAYERS.map((l) => l[0]).filter((l) => !settings.hidden.includes(l));

  /** The staff that a chord symbol at this place belongs to: the one below, unless the point is inside of the lines. */
  function below(x, y, closest) {
    const own = page.staves.flatMap((s, i) => (centerY(s, x) + 2 * spacingAt(s, x) > y && x > ends(s)[0] - 40 && x < ends(s)[1] + 40 ? [[centerY(s, x), i]] : []));
    return own.sort((a, b) => a[0] - b[0])[0]?.[1] ?? closest;
  }

  /** Place for a new symbol under the pointer. */
  function placeAt(layer, x, y) {
    if (layer === 'texts') return { x, y, label: last.texts.text };
    const staff = staffAt(page, x, y, 10);
    if (staff < 0) return null;
    if (layer === 'lyrics') {
      const note = noteNear(staff, x);
      return note === undefined ? null : { note };
    }
    const s = page.staves[staff];
    const step = stepAt(s, x, y);
    if (['barlines', 'changes', 'keychanges'].includes(layer)) return { staff, x };
    if (layer === 'endings') return { staff: below(x, y, staff), x, ...bracket(below(x, y, staff), x, y) };
    if (layer === 'jumps') return { staff, x, y, label: last.jumps.kind };
    if (layer === 'dynamics') return { staff, x, y, label: last.dynamics.mark };
    if (layer === 'directions') return { staff, x, y, label: last.directions.text };
    if (layer === 'articulations') return beside({ staff, x, y, label: ARTICULATIONS[last.articulations.kind] });
    if (layer === 'fingerings') return finger({ staff, x, y, label: last.fingerings.digit });
    if (layer === 'hairpins' || layer === 'octaves') return { staff, x, ...spread(staff, x, y) };
    if (layer === 'pedallines') return { staff, x, ...pedalAt(staff, x, y) };
    if (layer === 'trilllines') return { staff, x, ...wavesAt(staff, x, y) };
    if (layer === 'chords') return { staff: below(x, y, staff), x, y, label: last.chords.text };
    if (layer === 'rests') return { staff, x, step: Math.abs(step) < 5 ? 0 : 2 * Math.round(step / 2) };
    return { staff, x, step: stepOn(s, step), label: nameAt(s, step, x) };
  }

  /** Place of the dragged symbol. */
  function moved(d, x, y) {
    const { layer, index } = d.target;
    const item = page[layer][index];
    if (hasEnds(layer)) return pulled(item, d.end, x - d.x, y - d.y);
    const [px, py] = [item.x + x - d.x, item.y + y - d.y];
    if (layer === 'lyrics') {
      const note = hit(page, ['notes'], x, y, 14 * pixel())?.index ?? noteNear(item.staff, x);
      return { note, x, y, label: item.text };
    }
    if (layer === 'texts') return { x: px, y: py, w: item.w, h: item.h, label: item.text };
    const staff = page.staves[item.staff];
    if (['barlines', 'changes', 'keychanges'].includes(layer)) return { staff: item.staff, x: px };
    if (layer === 'jumps') return { staff: item.staff, x: px, y: py, label: item.kind };
    if (layer === 'dynamics') return { staff: item.staff, x: px, y: py, label: item.mark };
    if (layer === 'directions') return { staff: item.staff, x: px, y: py, label: item.text };
    if (layer === 'articulations') return beside({ staff: item.staff, x: px, y: py, label: ARTICULATIONS[item.kind] }, item);
    if (layer === 'fingerings') return finger({ staff: item.staff, x: px, y: py, label: item.digit }, item);
    if (layer === 'chords') return { staff: item.staff, x: px, y: py, on: item.on + x - d.x, label: item.text };
    // Inside the lines of another staff, the symbol changes to that one.
    const other = staffAt(page, x, y, 2.6);
    if (other >= 0 && other !== item.staff) {
      const step = stepAt(page.staves[other], px, py);
      return { staff: other, x: px, step: layer === 'rests' ? 0 : stepOn(page.staves[other], step), label: layer === 'rests' ? '' : nameAt(page.staves[other], step, px) };
    }
    const steps = Math.round((-2 * (y - d.y)) / spacingAt(staff, x));
    const step = item.step + (layer === 'rests' ? 2 * Math.round(steps / 2) : steps);
    return { staff: item.staff, x: px, step: layer === 'rests' ? step : stepOn(staff, step), label: layer === 'rests' ? '' : nameAt(staff, step, px) };
  }

  const frameOf = (staff) => {
    const end = (e) => [corner(staff, [e, 0])[0], corner(staff, [e, 0])[1], corner(staff, [e, 4])[1]];
    return { left: end('left'), right: end('right') };
  };
  function framed(d, x, y) {
    if (!d.corner) return { left: [d.x, d.y, y], right: [x, d.y, y] };
    const frame = frameOf(page.staves[d.target.index]);
    const [end, line] = d.corner;
    frame[end][0] += x - d.x;
    frame[end][line ? 2 : 1] += y - d.y;
    return frame;
  }

  function target(e, x, y) {
    if (selection?.layer === 'staves') {
      const staff = page.staves[selection.index];
      const c = CORNERS.find((c) => Math.hypot(corner(staff, c)[0] - x, corner(staff, c)[1] - y) < 14 * pixel());
      if (c) return { target: selection, corner: c };
    }
    // Ties and slurs are drawn from note to note.
    const layers = { curves: ['notes'], lyrics: ['lyrics', 'notes'] }[tool] ?? (tool ? [tool] : visible());
    const found = hit(page, layers, x, y, reach(e));
    return { target: found && { layer: found.layer, index: found.index } };
  }

  svg.addEventListener('pointerdown', (e) => {
    if (!page || e.button) return;
    const [x, y] = point(e);
    const d = { x, y, ...target(e, x, y), draws: tool === 'staves' };
    const same = d.target && d.target.layer === selection?.layer && d.target.index === selection.index;
    // A finger scrolls the page unless it is on the selected symbol.
    d.movable = d.draws || d.corner || (d.target && d.target.layer !== 'signatures' && (same || e.pointerType === 'mouse'));
    // This tool only points at notes.
    if (tool === 'lyrics' && d.target?.layer === 'notes') d.movable = false;
    linking(d, e, tips, (i) => center(i));
    if (hasEnds(d.target?.layer)) {
      // Close to an end or a tip, only that one moves.
      const { from, to, changes } = page[d.target.layer][d.target.index];
      const near = [from[0], to[0], ...(changes ?? [])].map((end) => Math.abs(end - x));
      const least = Math.min(...near);
      if (least < Math.min(14 * pixel(), 0.3 * (to[0] - from[0]))) d.end = near.indexOf(least);
    }
    drag = d;
    if (d.movable) svg.setPointerCapture(e.pointerId);
  });
  svg.addEventListener('pointermove', (e) => {
    if (!page) return;
    const [x, y] = point(e);
    if (!drag) {
      if (tool === 'curves') {
        ghost(svg, page, tool, first === null || e.pointerType !== 'mouse' ? null : { from: center(first), to: [x, y], s: spacingAt(page.staves[page.notes[first].staff], x) });
        return;
      }
      const free = tool && tool !== 'staves' && e.pointerType === 'mouse' && !target(e, x, y).target;
      ghost(svg, page, tool, free ? placeAt(tool, x, y) : null);
      return;
    }
    drag.moving ||= drag.movable && Math.hypot(x - drag.x, y - drag.y) > 4 * pixel();
    if (!drag.moving) return;
    if (drag.link) ghost(svg, page, 'curves', { ...stretched(drag, x, y), s: spacingAt(page.staves[page.notes[drag.link.from].staff], x) });
    else if (drag.draws || drag.corner) ghost(svg, page, 'staves', framed(drag, x, y));
    else ghost(svg, page, drag.target.layer, moved(drag, x, y));
  });
  svg.addEventListener('pointerleave', () => drag || ghost(svg, page, '', null));
  svg.addEventListener('pointercancel', () => {
    drag = null;
    ghost(svg, page, '', null);
  });
  svg.addEventListener('pointerup', (e) => {
    if (!drag || !page) return;
    const d = drag;
    drag = null;
    ghost(svg, page, '', null);
    const [x, y] = point(e);
    if (d.moving) {
      if (d.link) linked(d, hit(page, ['notes'], x, y, 10 * pixel() + reach(e)));
      else if (d.draws && !d.corner) drawStaff(framed(d, x, y));
      else if (d.corner) {
        const frame = framed(d, x, y);
        const valid = frame.right[0] - frame.left[0] > 20 && ['left', 'right'].every((k) => frame[k][2] - frame[k][1] > 8);
        if (valid) commit([{ layer: 'staves', at: here(), new: frame }], stay());
      } else {
        select(d.target);
        if (hasEnds(d.target.layer)) reshape(d.target.layer, page[d.target.layer][d.target.index], moved(d, x, y));
        else move(moved(d, x, y));
      }
      return;
    }
    click(d.target, x, y);
  });

  /** Prepares dragging from a note while adding a curve, or dragging the closer end of a curve. */
  function linking(d, e, ends, centerOf) {
    const { target } = d;
    if (tool === 'curves') {
      d.movable = Boolean(target) && e.pointerType === 'mouse';
      if (target) d.link = { from: target.index, fixed: centerOf(target.index) };
    } else if (target?.layer === 'curves' && !d.corner) {
      const curve = page.curves[target.index];
      const [a, b] = ends(curve).map((p) => Math.hypot(p[0] - d.x, p[1] - d.y));
      const end = a < b ? 'from' : 'to';
      const from = end === 'from' ? curve.to : curve.from;
      d.link = { from, end, fixed: centerOf(from) };
    }
  }
  /** Both ends of the curve that is being dragged, from left to right. */
  const stretched = ({ link }, x, y) => (x < link.fixed[0] ? { from: [x, y], to: link.fixed } : { from: link.fixed, to: [x, y] });
  /** The dragged end was dropped on a note, or on nothing. */
  function linked({ link, target }, found) {
    if (link.end) select(target);
    if (found?.layer !== 'notes') return;
    if (link.end) attach(link.end, found.index);
    else connect(link.from, found.index);
  }
  /** Clicks on the first and the last note of a new curve. */
  function chain(found) {
    if (found?.layer !== 'notes') return;
    if (first === null || page.notes[first].chord === page.notes[found.index].chord) first = found.index;
    else {
      connect(first, found.index);
      first = null;
    }
    $('toolHint').textContent = first === null ? HINTS.curves : `From ${page.notes[first].name}: now click the last note.`;
  }

  function drawStaff({ left: [x0, y0, y1], right: [x1] }) {
    const [l, r, t, b] = [Math.min(x0, x1), Math.max(x0, x1), Math.min(y0, y1), Math.max(y0, y1)];
    if (r - l < 40 || b - t < 12) return;
    commit([{ layer: 'staves', at: null, new: { left: [l, t, b], right: [r, t, b] } }], { layer: 'staves', x: (l + r) / 2, y: (t + b) / 2 });
    setTool('');
  }

  function click(found, x, y) {
    if (tool === 'curves') {
      chain(found);
      return;
    }
    if (tool === 'lyrics' && found?.layer !== 'lyrics') {
      const place = found ? { note: found.index } : placeAt(tool, x, y);
      if (place) sing(place.note);
      return;
    }
    if (found?.layer === 'signatures') {
      pick({ layer: 'staves', index: page.signatures[found.index].staff });
      return;
    }
    if (found) {
      pick(found);
      return;
    }
    if (tool && tool !== 'staves') {
      const place = placeAt(tool, x, y);
      if (place) add(tool, place);
      return;
    }
    const index = staffAt(page, x, y, 2.6);
    if (index < 0) {
      select(null);
      return;
    }
    const measure = page.barlines.filter((b) => b.staff === index && b.x < x).length;
    pick({ layer: 'staves', index, measure });
  }

  // ---- Pointer on the new engraving ----

  const paper = $('engraved');
  /** The engraving shows the current result, so that its symbols can be found on the page. */
  const current = () => page && paper.xml === page.musicxml;

  /** They have no step on the staff. */
  const FREE = ['dynamics', 'directions', 'articulations', 'fingerings', 'hairpins', 'octaves', 'pedallines', 'trilllines', 'barlines', 'chords', 'endings', 'jumps', 'keychanges'];
  /** Where the dragged symbol, or a new one, would go: on the screen and on the page. */
  function drop(d, x, y) {
    const { layer, index } = d.target;
    const item = page[layer][index];
    if (layer === 'lyrics') {
      const under = hitEngraved(paper, page, x, y, 14);
      const near = under?.layer === 'notes' ? under.index : engravedNote(x, y, item.staff);
      return near === undefined ? null : { place: { note: near }, shown: { x, y, line: d.line, head: headAt(paper, near), label: item.text } };
    }
    const [cx, cy] = [x + d.dx, y + d.dy];
    const under = staffUnder(paper, page, x, y);
    // Far above or below its lines, a note still belongs to its own staff.
    const line = under >= 0 && under !== item.staff ? null : d.line;
    const place = placeOn(paper, page, cx, line ? line.y : cy);
    if (!place) return null;
    if (line) {
      // Same system, but maybe another measure.
      if (page.staves[place.staff].system !== page.staves[item.staff].system) return null;
      place.staff = item.staff;
      place.line = { ...place.line, y: line.y, s: line.s };
      place.step = Math.round((-2 * (cy - line.y)) / line.s);
      place.y = centerY(page.staves[item.staff], place.x) + ((cy - line.y) / line.s) * spacingAt(page.staves[item.staff], place.x);
    }
    const still = Math.abs(x - d.x) < 0.8 * place.line.s && !['barlines', 'keychanges'].includes(layer);
    if (still) place.x = item.x;
    const shown = { ...place, x: still ? d.x + d.dx : cx, y: cy };
    if (layer === 'notes') shown.label = labelOf(page, place);
    if (layer === 'rests') place.step = shown.step = place.staff === item.staff ? item.step + 2 * Math.round((d.y - y) / place.line.s) : 0;
    if (FREE.includes(layer)) {
      delete shown.step;
      delete place.step;
    }
    if (layer === 'chords') {
      // The text starts at its note.
      Object.assign(place, { on: still ? item.on : place.x, y: item.y });
      shown.label = item.text;
    }
    if (['dynamics', 'directions', 'articulations', 'fingerings', 'hairpins', 'octaves', 'pedallines', 'trilllines', 'endings', 'jumps'].includes(layer) && still && place.staff === item.staff && Math.abs(y - d.y) < place.line.s) place.y = item.y;
    if (layer === 'articulations') {
      Object.assign(place, beside(place, item));
      shown.label = ARTICULATIONS[item.kind];
    }
    if (layer === 'fingerings') {
      Object.assign(place, finger(place, item));
      shown.label = item.digit;
    }
    return { place, shown };
  }

  /** Note of the new engraving that is closest to a point, in the given or the closest staff. */
  function engravedNote(x, y, staff) {
    const place = placeOn(paper, page, x, y);
    if (!place) return undefined;
    const own = staff !== undefined && page.staves[staff].system === page.staves[place.staff].system ? staff : place.staff;
    const all = page.notes.flatMap((n, i) => (n.staff === own ? [[Math.abs(headAt(paper, i)[0] - x), i]] : []));
    return all.sort((a, b) => a[0] - b[0])[0]?.[1];
  }

  /** Place for a new symbol in the new engraving. */
  function fresh(layer, x, y) {
    const place = placeOn(paper, page, x, y);
    if (!place) return null;
    if (layer === 'lyrics') {
      const note = engravedNote(x, y);
      return note === undefined ? null : { place: { note }, shown: { x, y, line: place.line, head: headAt(paper, note) } };
    }
    if (layer === 'rests') place.step = Math.abs(place.step) < 5 ? 0 : 2 * Math.round(place.step / 2);
    const shown = { ...place, x, y, label: layer === 'notes' ? labelOf(page, place) : layer === 'dynamics' ? last.dynamics.mark : layer === 'chords' ? last.chords.text : layer === 'jumps' ? last.jumps.kind : layer === 'directions' ? last.directions.text : '' };
    if (FREE.includes(layer)) delete shown.step;
    if (layer === 'articulations') {
      const found = beside(place);
      if (!found) return null;
      Object.assign(place, found);
      shown.label = ARTICULATIONS[last.articulations.kind];
    }
    if (layer === 'fingerings') {
      const found = finger(place);
      if (!found) return null;
      Object.assign(place, found);
      shown.label = last.fingerings.digit;
    }
    return { place, shown };
  }

  paper.addEventListener('pointerdown', (e) => {
    if (!current() || e.button) return;
    const [x, y] = [e.clientX, e.clientY];
    let found = hitEngraved(paper, page, x, y, e.pointerType === 'mouse' ? 3 : 14);
    const wantedLayers = { curves: ['notes'], lyrics: ['lyrics', 'notes'] }[tool] ?? [tool];
    if (tool && found && !wantedLayers.includes(found.layer)) found = null;
    const d = { x, y, target: found && { layer: found.layer, index: found.index, measure: found.measure } };
    if (found && found.layer !== 'staves') {
      const { box } = found;
      [d.dx, d.dy] = [box.left + box.width / 2 - x, found.layer === 'barlines' ? 0 : box.top + box.height / 2 - y];
      const item = page[found.layer][found.index];
      if (found.layer === 'chords') d.dx = box.left + 4 - x;
      // The staff the symbol belongs to, which is not always the closest one.
      d.line = lineAt(paper, page, item.staff, x, y);
      const same = selection?.layer === found.layer && selection.index === found.index;
      d.movable = Boolean(d.line) && (same || e.pointerType === 'mouse') && !(tool === 'lyrics' && found.layer === 'notes');
    }
    linking(d, e, (c) => [headAt(paper, c.from), headAt(paper, c.to)], (i) => headAt(paper, i));
    drag = d;
    if (d.movable) paper.setPointerCapture(e.pointerId);
  });
  paper.addEventListener('pointermove', (e) => {
    if (!current()) return;
    const [x, y] = [e.clientX, e.clientY];
    if (!drag) {
      if (tool === 'curves') {
        preview(tool, paper, first === null || e.pointerType !== 'mouse' ? null : { from: headAt(paper, first), to: [x, y], s: 8 });
        return;
      }
      const free = tool && e.pointerType === 'mouse';
      preview(tool, paper, (free && fresh(tool, x, y)?.shown) || null);
      return;
    }
    drag.moving ||= drag.movable && Math.hypot(x - drag.x, y - drag.y) > 4;
    if (drag.moving && drag.link) preview('curves', paper, { ...stretched(drag, x, y), s: 8 });
    else if (drag.moving) preview(drag.target.layer, paper, drop(drag, x, y)?.shown ?? null);
  });
  paper.addEventListener('pointerleave', () => drag || preview('', paper, null));
  paper.addEventListener('pointercancel', () => {
    drag = null;
    preview('', paper, null);
  });
  paper.addEventListener('pointerup', (e) => {
    const d = drag;
    drag = null;
    preview('', paper, null);
    if (!d || !current()) return;
    const [x, y] = [e.clientX, e.clientY];
    if (d.moving && d.link) {
      linked(d, hitEngraved(paper, page, x, y, 14));
      return;
    }
    if (d.moving) {
      const to = drop(d, x, y);
      select(d.target);
      if (to) move(to.place);
      return;
    }
    if (Math.hypot(x - d.x, y - d.y) > 8) return;
    if (tool === 'curves') {
      chain(d.target);
      return;
    }
    if (tool === 'lyrics' && d.target?.layer !== 'lyrics') {
      const note = d.target?.index ?? engravedNote(x, y);
      if (note !== undefined) sing(note);
      return;
    }
    if (d.target) {
      pick(d.target.layer === 'staves' ? d.target : { layer: d.target.layer, index: d.target.index });
      return;
    }
    const to = fresh(tool || 'staves', x, y);
    if (!to) select(null);
    else if (tool) add(tool, tool === 'barlines' ? { staff: to.place.staff, x: to.place.x } : to.place);
    else pick({ layer: 'staves', index: to.place.staff, measure: to.place.measure });
  });

  // ---- Keyboard ----

  /** Next symbol of the same kind on the page; notes and rests are taken together. */
  function neighbor(direction) {
    const timed = selection.layer === 'notes' || selection.layer === 'rests';
    const all = (timed ? ['notes', 'rests'] : [selection.layer]).flatMap((layer) => page[layer].map((item, index) => ({ layer, index, item })));
    all.sort((a, b) => a.item.staff - b.item.staff || (a.item.verse ?? 0) - (b.item.verse ?? 0) || a.item.x - b.item.x || (a.item.step ?? 0) - (b.item.step ?? 0));
    const i = all.findIndex((o) => o.layer === selection.layer && o.index === selection.index);
    const next = all[i + direction];
    if (next) select({ layer: next.layer, index: next.index });
  }

  /** Does the editor have the page for itself, or was it used last? Then it takes keys, and files that are pasted. */
  let used = false;
  const mine = () => host.hasAttribute('whole-page') || used;
  for (const type of ['pointerdown', 'focusin']) {
    addEventListener(type, (e) => (used = e.composedPath().includes(host)), { capture: true, signal: gone.signal });
  }

  addEventListener('keydown', onKey, { signal: gone.signal });
  function onKey(e) {
    // Inside of the editor, the event only shows the editor as its target.
    const target = e.composedPath()[0];
    const field = 'input[type=text], select, input[type=range]';
    // After a click on a symbol, the focus is on what is around the editor: the page or a dialog.
    const near = e.composedPath().includes(host) || (target instanceof Node && target.contains(host));
    if (crop) {
      if (e.key === 'Escape' && mine() && near) crop.close();
      return;
    }
    if (!page || !mine() || e.altKey || target.closest?.(field) || !near) return;
    const command = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    const run = (action) => {
      e.preventDefault();
      action();
    };
    if (command) {
      if (k === 'z') run(e.shiftKey ? redo : undo);
      else if (k === 'y') run(redo);
      return;
    }
    if (k === 'escape') {
      if (tool) setTool('');
      else select(null);
      return;
    }
    if (!selection || target.closest?.('input[type=radio], input[type=checkbox]')) return;
    const { layer } = selection;
    if (k === 'delete' || k === 'backspace') {
      run(remove);
      return;
    }
    if (layer === 'staves') return;
    const item = page[layer][selection.index];
    if (k === 'enter' && isText(layer)) run(focusField);
    if (k === 'arrowleft') run(() => neighbor(-1));
    if (k === 'arrowright') run(() => neighbor(1));
    const up = { arrowup: 1, arrowdown: -1 }[k];
    if (up && item.step !== undefined) run(() => change({ step: item.step + up * (layer === 'rests' ? 2 : 1) }));
    if (layer !== 'notes' && layer !== 'rests') return;
    const value = { 1: 1, 2: 2, 4: 4, 8: 8, 6: 16, 3: 32 }[k];
    if (value) run(() => change({ value }));
    if (k === '.') run(() => change({ dots: (item.dots + 1) % 4 }));
  }

  // ---- Controls ----

  for (const [value, label] of TOOLS) {
    const input = Object.assign(document.createElement('input'), { type: 'radio', name: 'tool', value, checked: !value });
    input.addEventListener('change', () => setTool(value));
    const row = document.createElement('label');
    row.append(input, label);
    $('toolList').append(row);
  }
  for (const [layer, label] of LAYERS) {
    const row = Object.assign(document.createElement('label'), { className: 'layer' });
    row.style.setProperty('--c', `var(--${layer})`);
    const input = Object.assign(document.createElement('input'), { type: 'checkbox', id: `show-${layer}` });
    input.checked = !settings.hidden.includes(layer);
    input.addEventListener('change', () => {
      settings.hidden = LAYERS.map((l) => l[0]).filter((l) => !$(`show-${l}`).checked);
      save();
      apply();
    });
    row.append(input, label, Object.assign(document.createElement('b'), { id: `n-${layer}` }));
    $('layers').append(row);
  }
  for (const id of ['alpha', 'photo', 'zoom']) {
    $(id).value = settings[id];
    $(id).addEventListener('input', () => {
      settings[id] = Number($(id).value);
      save();
      apply();
    });
  }
  root.querySelectorAll('[name=view]').forEach((input) => {
    input.checked = input.value === settings.look;
    input.addEventListener('change', () => {
      settings.look = input.value;
      save();
      setTool('');
      engrave();
      apply();
      if (page) select(selection);
    });
  });
  $('sure').checked = settings.sure;
  $('sure').addEventListener('change', () => {
    settings.sure = $('sure').checked;
    save();
    apply();
  });
  $('doubtful').addEventListener('click', nextDoubtful);
  $('undo').addEventListener('click', undo);
  $('redo').addEventListener('click', redo);
  $('reset').addEventListener('click', () => {
    undone.push(...steps.reverse());
    steps = [];
    afterwards();
  });
  $('problem').addEventListener('click', nextProblem);
  function saveFile(musicxml, part) {
    const file = `${name || 'segno'}${part}.musicxml`;
    // The website may take the notes instead.
    if (!tell('segno-download', { musicxml, name: file }, { cancelable: true })) return;
    const link = document.createElement('a');
    link.href = URL.createObjectURL(new Blob([musicxml], { type: 'application/vnd.recordare.musicxml+xml' }));
    link.download = file;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 10000);
  }
  $('download').addEventListener('click', () => saveFile(page.musicxml, listed().length > 1 ? `-page-${shownIndex() + 1}` : ''));
  $('downloadAll').addEventListener('click', downloadAll);
  $('finish').hidden = !host.hasAttribute('in-dialog');
  $('cancel').addEventListener('click', () => tell('segno-cancel'));
  $('done').addEventListener('click', async () => {
    const own = book;
    $('done').disabled = true;
    try {
      const musicxml = listed(own).length > 1 ? await wholePiece() : page.musicxml;
      tell('segno-done', { musicxml, name });
    } catch (e) {
      if (own === book) failed(e.message);
    }
    if (own === book) offerAll();
    buttons();
  });

  /** Opens files of the user: several images are the pages of one piece. */
  function load(files) {
    const all = [...files];
    if (!all.length || host.hasAttribute('no-open')) return;
    all.sort((a, b) => (a.name ?? '').localeCompare(b.name ?? '', undefined, { numeric: true }));
    open(all, titleOf(all[0]));
  }
  /** Name of a file without its extension. */
  const titleOf = (file) => (isAddress(file) ? decodeURIComponent(String(file).split(/[?#]/)[0].split('/').at(-1)) : (file.name ?? '')).replace(/\.\w+$/, '');
  $('pdfPage').addEventListener('change', () => openPage(+$('pdfPage').value));
  $('turn').addEventListener('click', turnPage);
  $('crop').addEventListener('click', cropPage);
  $('file').addEventListener('change', () => {
    // The list is emptied together with the field.
    const files = [...$('file').files];
    $('file').value = '';
    load(files);
  });
  /** Files are dropped on the editor, or anywhere if it has the page for itself. */
  const onDrag = (type, action) => {
    const listen = (e) => {
      if (!host.hasAttribute('no-open') && (host.hasAttribute('whole-page') || e.composedPath().includes(host))) action(e);
    };
    addEventListener(type, listen, { signal: gone.signal });
  };
  onDrag('dragover', (e) => {
    e.preventDefault();
    $('main').classList.add('drag');
  });
  onDrag('drop', (e) => {
    e.preventDefault();
    $('main').classList.remove('drag');
    load(e.dataTransfer.files);
  });
  for (const target of [window, host]) {
    target.addEventListener('dragleave', (e) => (target === window && e.relatedTarget) || $('main').classList.remove('drag'), { signal: gone.signal });
  }
  addEventListener(
    'paste',
    (e) => {
      if (mine()) load([...(e.clipboardData?.files ?? [])].filter((f) => f.type.startsWith('image/') || f.type === 'application/pdf'));
    },
    { signal: gone.signal },
  );
  const resized = new ResizeObserver(() => apply());
  resized.observe(host);
  image.addEventListener('load', apply);

  pages();
  select(null);
  setTool('');
  show();
  status(host.hasAttribute('no-open') ? 'No page is open.' : 'Open an image or a PDF.');

  return {
    open(sources, title) {
      if (sources.length) open(sources, title ?? titleOf(sources[0]));
    },
    showPage(index) {
      if (book && index !== shownIndex() && listed()[index]) openPage(index);
    },
    wholePiece,
    get page() {
      return page;
    },
    get index() {
      return shownIndex();
    },
    get count() {
      return listed().length;
    },
    close() {
      job++;
      crop?.close();
      gone.abort();
      resized.disconnect();
      [worker, pdf, engraver].forEach((h) => h?.stop());
      if (url) URL.revokeObjectURL(url);
    },
  };
}

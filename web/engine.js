// Opens images and PDF files and reads their notes in workers, without showing anything.

/** Larger images only take longer. */
const MAX_SIDE = 3500;

const base = import.meta.url;
/**
 * Browsers only start workers of the same website, but such a worker may import a script from another one. Webpack puts the path
 * on the disk (`file:`) in place of the address, and takes care of the workers itself.
 */
const isForeign = () => /^https?:/.test(base) && new URL(base).origin !== location.origin;
const foreign = (file) => {
  const url = URL.createObjectURL(new Blob([`import ${JSON.stringify(new URL(file, base).href)};`], { type: 'text/javascript' }));
  return new Worker(url, { type: 'module' });
};
// The addresses are written out because bundlers look for exactly this form.
const WORKERS = {
  recognition: () => (isForeign() ? foreign('worker.js') : new Worker(new URL('./worker.js', import.meta.url), { type: 'module' })),
  pdf: () => (isForeign() ? foreign('pdf-worker.js') : new Worker(new URL('./pdf-worker.js', import.meta.url), { type: 'module' })),
  engraving: () => (isForeign() ? foreign('engrave.js') : new Worker(new URL('./engrave.js', import.meta.url), { type: 'module' })),
};
const LOST = { recognition: 'the recognition was not loaded', pdf: 'its reader was not loaded', engraving: 'Verovio was not loaded' };

/**
 * Starts a worker. `ask` sends a message and promises the answer, `send` sends one whose answer goes to `other`; `lost` is
 * called if the worker does not work at all.
 */
export function helper(kind, { other, lost } = {}) {
  const worker = WORKERS[kind]();
  const asked = new Map();
  let questions = 0;
  let alive = false;
  /** Why it does not answer any more */
  let ended = null;
  const giveUp = (error) => {
    asked.forEach(({ no }) => no(error));
    asked.clear();
  };
  worker.onmessage = ({ data }) => {
    alive = true;
    const question = asked.get(data.id);
    if (!question) {
      other?.(data);
      return;
    }
    asked.delete(data.id);
    if (data.error) question.no(new Error(data.error));
    else question.ok(data);
  };
  worker.onerror = () => {
    const error = new Error(LOST[kind]);
    if (!alive) ended = error;
    giveUp(error);
    lost?.(LOST[kind]);
  };
  return {
    send: (message) => worker.postMessage(message),
    ask(message, transfer = []) {
      const id = `ask-${++questions}`;
      return new Promise((ok, no) => {
        if (ended) {
          no(ended);
          return;
        }
        asked.set(id, { ok, no });
        worker.postMessage({ ...message, id }, transfer);
      });
    },
    stop(reason = new Error('stopped')) {
      worker.terminate();
      ended = reason;
      giveUp(reason);
    },
  };
}

// ---- Files ----

const isPdf = async (source) =>
  source instanceof Blob && new TextDecoder('latin1').decode(await source.slice(0, 1024).arrayBuffer()).includes('%PDF-');

async function download(address) {
  const response = await fetch(address).catch(() => null);
  if (!response?.ok) throw new Error(`The file could not be loaded (${response?.status ?? 'no connection'}).`);
  return response.blob();
}
export const isAddress = (source) => typeof source === 'string' || source instanceof URL;

/**
 * The pages of a PDF or of images that belong together: { count, load: opens one of them }. `sources`: files, addresses,
 * or whatever else the browser can draw, such as a canvas. `pdf()`: the helper that draws PDF pages.
 */
export async function bookOf(sources, pdf) {
  const files = await Promise.all(sources.map((source) => (isAddress(source) ? download(source) : source)));
  for (const file of files) {
    if (await isPdf(file)) return pdfBook(await file.arrayBuffer(), pdf());
  }
  return { count: files.length, load: (index) => imagePage(files[index]) };
}

async function pdfBook(file, pdf) {
  const failed = (e) => Promise.reject(new Error(`The PDF could not be read (${e.message}).`));
  const { pages: count } = await pdf.ask({ file }, [file]).catch(failed);
  const load = async (index) => {
    const { gray, width, height } = await pdf.ask({ index }).catch(failed);
    const canvas = Object.assign(document.createElement('canvas'), { width, height });
    const pixels = new ImageData(width, height);
    for (let i = 0; i < gray.length; i++) pixels.data.set([gray[i], gray[i], gray[i], 255], 4 * i);
    canvas.getContext('2d').putImageData(pixels, 0, 0);
    return { canvas, gray, width, height };
  };
  return { count, load };
}

async function imagePage(source) {
  const bitmap = await createImageBitmap(source).catch(() => {
    throw new Error('This file is not an image the browser can open. Try a PNG, JPEG or PDF.');
  });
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
  return { canvas, blob: source instanceof Blob ? source : null, gray, width, height };
}

// ---- Several pages ----

/** So many pages are read at the same time; each of them takes a processor core and memory. */
const readersFor = (count) => Math.min(count, 4, navigator.hardwareConcurrency || 2, navigator.deviceMemory || 4);

/**
 * Reads pages, several at once, until the worker `main` knows the notes of all of them.
 * - `scan(index)`: the message that lets a worker read this page, or null to stop
 * - `isNew()`: is this the first message for `main` about these pages?
 * - `skip(index)`: is the page known in the meantime?
 * - `done(index, page)`: is called after each page; `page` is only there if the message has `whole`
 */
export async function readPages(main, indices, { scan, isNew, skip = () => false, done }) {
  const missing = [...indices];
  const readWith = async (reader) => {
    while (missing.length) {
      const index = missing.shift();
      const message = await scan(index);
      if (!message) return;
      let page;
      try {
        if (reader === main) {
          ({ page } = await main.ask({ ...message, index, clear: isNew() }));
        } else {
          const answer = await reader.ask({ ...message, index, save: true, clear: true });
          if (!skip(index)) await main.ask({ saved: answer.saved, index, clear: isNew() });
          ({ page } = answer);
        }
      } catch (e) {
        missing.length = 0;
        throw new Error(`Page ${index + 1} could not be read (${e.message}).`);
      }
      done(index, page);
    }
  };
  const count = readersFor(missing.length);
  if (count < 2) return readWith(main);
  const readers = Array.from({ length: count }, () => helper('recognition'));
  try {
    await Promise.all(readers.map(readWith));
  } finally {
    readers.forEach((reader) => reader.stop());
  }
}

/**
 * Reads the notes of one or several pages without showing anything. Several images are the pages of one piece.
 * Answers { musicxml, pages }: the whole piece, and what was found on each page.
 */
export async function recognize(source, { onProgress, signal } = {}) {
  signal?.throwIfAborted();
  const sources = Array.isArray(source) || (globalThis.FileList && source instanceof FileList) ? [...source] : [source];
  if (!sources.length) throw new Error('There is no file to read.');
  const helpers = [];
  const start = (kind) => {
    signal?.throwIfAborted();
    helpers.push(helper(kind));
    return helpers.at(-1);
  };
  const stop = () => helpers.forEach((h) => h.stop(signal?.reason));
  signal?.addEventListener('abort', stop);
  try {
    const book = await bookOf(sources, () => start('pdf'));
    const main = start('recognition');
    const pages = [];
    let [fresh, read] = [true, 0];
    onProgress?.({ read, count: book.count });
    await readPages(main, Array(book.count).keys(), {
      isNew: () => fresh && !(fresh = false),
      scan: async (index) => {
        const { gray, width, height } = await book.load(index);
        return signal?.aborted ? null : { gray, width, height, turn: null, edits: [[], [], [], []], whole: true };
      },
      done: (index, page) => {
        pages[index] = page;
        onProgress?.({ read: ++read, count: book.count });
      },
    });
    signal?.throwIfAborted();
    const { musicxml } = await main.ask({ count: book.count });
    return { musicxml, pages };
  } catch (e) {
    throw signal?.aborted ? signal.reason : e;
  } finally {
    signal?.removeEventListener('abort', stop);
    stop();
  }
}

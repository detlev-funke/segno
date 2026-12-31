// Opens images and PDF files and reads their notes in workers, without showing anything.
import { openGray, openImage, pagesOf, placed } from './sheets.js';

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
 * The images of a piece, which are files or the pages of a PDF: { count, load: opens one of them }. A photo of a double page
 * has two pages. `sources`: files, addresses, or whatever else the browser can draw, such as a canvas. `pdf()`: the helper that
 * draws PDF pages.
 */
export async function bookOf(sources, pdf) {
  const files = await Promise.all(sources.map((source) => (isAddress(source) ? download(source) : source)));
  for (const file of files) {
    if (await isPdf(file)) return pdfBook(await file.arrayBuffer(), pdf());
  }
  return { count: files.length, load: (index) => openImage(files[index]) };
}

async function pdfBook(file, pdf) {
  const failed = (e) => Promise.reject(new Error(`The PDF could not be read (${e.message}).`));
  const { pages: count } = await pdf.ask({ file }, [file]).catch(failed);
  return { count, load: async (index) => openGray(await pdf.ask({ index }).catch(failed)) };
}

// ---- Several pages ----

/** So many images are read at the same time; each of them takes a processor core and memory. */
const readersFor = (count) => Math.min(count, 4, navigator.hardwareConcurrency || 2, navigator.deviceMemory || 4);

/** The worker knows a page by this number, which stays the same if other images turn out to have two pages. */
export const slotOf = (image, part) => 2 * image + part;

/**
 * Reads the pages of images, several at once, until the worker `main` knows the notes of all of them.
 * - `scans(image, worker)`: a message for each page of the image that lets a worker read it, with its `index`; null to stop
 * - `isNew()`: is this the first message for `main` about these pages?
 * - `skip(index)`: is the page known in the meantime?
 * - `done(index, page, turns)`: is called after each page; `page` is only there if the message has `whole`
 */
export async function readPages(main, images, { scans, isNew, skip = () => false, done }) {
  const missing = [...images];
  const readWith = async (reader) => {
    while (missing.length) {
      const image = missing.shift();
      try {
        const messages = await scans(image, reader);
        if (!messages) return;
        for (const message of messages) {
          const { index } = message;
          let answer;
          if (reader === main) {
            answer = await main.ask({ ...message, clear: isNew() });
          } else {
            answer = await reader.ask({ ...message, save: true, clear: true });
            if (!skip(index)) await main.ask({ saved: answer.saved, index, clear: isNew() });
          }
          done(index, answer.page, answer.turns);
        }
      } catch (e) {
        missing.length = 0;
        throw new Error(`Page ${image + 1} could not be read (${e.message}).`);
      }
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
 * Reads the notes of one or several pages without showing anything. Several images are the pages of one piece, and photos can
 * show two of them. With `crop: false`, every image is one page. With `texts: false`, the title, who wrote it, further verses and
 * other text around the staves are not read, which saves about a third of the time.
 * Answers { musicxml, pages }: the whole piece, and what was found on each page.
 */
export async function recognize(source, { onProgress, signal, crop = true, texts = true } = {}) {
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
    /** By their numbers for the worker */
    const pages = new Map();
    let [fresh, read, count] = [true, 0, book.count];
    onProgress?.({ read, count });
    await readPages(main, Array(book.count).keys(), {
      isNew: () => fresh && !(fresh = false),
      scans: async (image, worker) => {
        const opened = await book.load(image);
        if (signal?.aborted) return null;
        const own = await pagesOf(opened, worker, crop ? null : []);
        opened.close();
        count += own.length - 1;
        return own.map((page, part) => {
          const index = slotOf(image, part);
          pages.set(index, { page, image });
          const { gray, width, height } = page;
          return { index, gray, width, height, turn: null, edits: [[], [], [], []], whole: true, texts };
        });
      },
      done: (index, found, turns) => {
        const { page, image } = pages.get(index);
        pages.set(index, placed(found, page, turns, image));
        onProgress?.({ read: ++read, count });
      },
    });
    signal?.throwIfAborted();
    const order = [...pages.keys()].sort((a, b) => a - b);
    const { musicxml } = await main.ask({ order });
    return { musicxml, pages: order.map((index) => pages.get(index)) };
  } catch (e) {
    throw signal?.aborted ? signal.reason : e;
  } finally {
    signal?.removeEventListener('abort', stop);
    stop();
  }
}

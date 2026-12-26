// Runs the recognition off the main thread, so that the page stays responsive.
const wasm = fetch(new URL('./omr_wasm.wasm', import.meta.url))
  .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(`omr_wasm.wasm: ${r.status}`))))
  .then((bytes) => WebAssembly.instantiate(bytes));

/**
 * With `gray`, opens a new image as page `index` and answers how many quarter `turns` clockwise it takes to be upright;
 * `turn` sets their number, `clear` begins a new document. With `edits`, reads the open image with these corrections.
 * With both, reads another page than the open one, where `edits` are the corrections for each number of turns; `save`
 * answers it in a form that another worker takes over with `saved`, and `whole` also what was found.
 * With `order`, answers the notes of the pages with these numbers as one document.
 * With `texts` as well, that page also gets the text that is not sung. For the open page, another worker reads it, so that this
 * one stays free for corrections: `source` answers what it needs, `prose` answers the text in it, and `lines` takes it over.
 * With `gray` and `original`, the size of an image, answers how to cut out its pages: those with these `corners`, or if that is
 * null, those that are found. With `cut`, one of these answers, and the `pixels` of that part of the original, answers the page.
 */
onmessage = async ({ data }) => {
  const { id, gray, width, height, turn, index, clear, edits, order, save, saved, whole, original, corners, cut, pixels, texts, source, prose, lines } = data;
  try {
    const { memory, ...run } = (await wasm).instance.exports;
    const send = (bytes) => {
      // Making room can replace the buffer, so it is only read afterwards.
      const address = run.page_input(bytes.length);
      new Uint8Array(memory.buffer, address, bytes.length).set(bytes);
    };
    const bytes = (length) => new Uint8Array(memory.buffer, run.page_result(), length);
    const result = (length) => new TextDecoder().decode(bytes(length));
    const sendJson = (value) => send(new TextEncoder().encode(JSON.stringify(value)));
    const recognize = (edits) => {
      sendJson(edits);
      return JSON.parse(result(run.page_run()));
    };
    const open = () => {
      send(gray);
      return run.page_open(width, height, turn ?? -1, index);
    };
    if (clear) run.document_clear();
    if (original) {
      send(gray);
      run.sheets_find(width, height, !corners);
      sendJson(corners);
      postMessage({ id, cuts: JSON.parse(result(run.sheets_cuts(...original))) });
    } else if (cut) {
      sendJson(cut);
      run.sheet_open();
      send(pixels);
      const page = bytes(run.sheet_cut()).slice();
      postMessage({ id, pixels: page }, [page.buffer]);
    } else if (order) {
      sendJson(order);
      const musicxml = result(run.document_run());
      postMessage(musicxml ? { id, musicxml } : { id, error: 'a page is missing' });
    } else if (source) {
      const page = bytes(run.prose_save()).slice();
      postMessage({ id, source: page }, [page.buffer]);
    } else if (prose) {
      send(prose);
      const read = bytes(run.prose_read()).slice();
      postMessage({ id, lines: read }, [read.buffer]);
    } else if (lines) {
      send(lines);
      run.prose_load();
      postMessage({ id });
    } else if (saved) {
      send(saved);
      postMessage(run.page_load(index) ? { id } : { id, error: 'its notes were not passed on' });
    } else if (gray && edits) {
      run.page_aside(false);
      const turns = open();
      let found = recognize(edits[turns]);
      const { error } = found;
      if (texts && !error) {
        sendJson(edits[turns]);
        found = JSON.parse(result(run.page_texts()));
      }
      run.page_aside(true);
      const page = save && !error ? bytes(run.page_save(index)).slice() : null;
      postMessage({ id, error, turns, saved: page, page: whole ? found : undefined }, page ? [page.buffer] : []);
    } else if (gray) {
      postMessage({ id, turns: open() });
    } else {
      const start = performance.now();
      const page = recognize(edits);
      postMessage({ id, page, error: page.error, ms: performance.now() - start });
    }
  } catch (e) {
    postMessage({ id, error: String(e.message ?? e) });
  }
};

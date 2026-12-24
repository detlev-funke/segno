// Runs the recognition off the main thread, so that the page stays responsive.
const wasm = fetch('omr_wasm.wasm')
  .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(`omr_wasm.wasm: ${r.status}`))))
  .then((bytes) => WebAssembly.instantiate(bytes));

/**
 * With `gray`, opens a new image as page `index` and answers how many quarter `turns` clockwise it takes to be upright;
 * `turn` sets their number, `clear` begins a new document. With `edits`, reads the open image with these corrections.
 * With both, reads another page than the open one, where `edits` are the corrections for each number of turns; `save`
 * answers it in a form that another worker takes over with `saved`.
 * With `count`, answers the notes of so many pages as one document.
 */
onmessage = async ({ data: { id, gray, width, height, turn, index, clear, edits, count, save, saved } }) => {
  try {
    const { memory, ...run } = (await wasm).instance.exports;
    const send = (bytes) => {
      // Making room can replace the buffer, so it is only read afterwards.
      const address = run.page_input(bytes.length);
      new Uint8Array(memory.buffer, address, bytes.length).set(bytes);
    };
    const bytes = (length) => new Uint8Array(memory.buffer, run.page_result(), length);
    const result = (length) => new TextDecoder().decode(bytes(length));
    const recognize = (edits) => {
      send(new TextEncoder().encode(JSON.stringify(edits)));
      return JSON.parse(result(run.page_run()));
    };
    const open = () => {
      send(gray);
      return run.page_open(width, height, turn ?? -1, index);
    };
    if (clear) run.document_clear();
    if (count) {
      const musicxml = result(run.document_run(count));
      postMessage(musicxml ? { id, musicxml } : { id, error: 'a page is missing' });
    } else if (saved) {
      send(saved);
      postMessage(run.page_load(index) ? { id } : { id, error: 'its notes were not passed on' });
    } else if (gray && edits) {
      run.page_aside(false);
      const { error } = recognize(edits[open()]);
      run.page_aside(true);
      const page = save && !error ? bytes(run.page_save(index)).slice() : null;
      postMessage({ id, error, saved: page }, page ? [page.buffer] : []);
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

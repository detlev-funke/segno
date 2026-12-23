// Runs the recognition off the main thread, so that the page stays responsive.
const wasm = fetch('omr_wasm.wasm')
  .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(`omr_wasm.wasm: ${r.status}`))))
  .then((bytes) => WebAssembly.instantiate(bytes));

/**
 * With `gray`, opens a new image and answers how many quarter `turns` clockwise it takes to be upright; `turn` sets
 * their number. With `edits`, reads the open image with these corrections.
 */
onmessage = async ({ data: { id, gray, width, height, turn, edits } }) => {
  try {
    const { page_input: input, page_open: open, page_run: run, page_result: result, memory } = (await wasm).instance.exports;
    const send = (bytes) => {
      // Making room can replace the buffer, so it is only read afterwards.
      const address = input(bytes.length);
      new Uint8Array(memory.buffer, address, bytes.length).set(bytes);
    };
    if (gray) {
      send(gray);
      postMessage({ id, turns: open(width, height, turn ?? -1) });
      return;
    }
    const start = performance.now();
    send(new TextEncoder().encode(JSON.stringify(edits)));
    const length = run();
    const page = JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, result(), length)));
    postMessage({ id, page, error: page.error, ms: performance.now() - start });
  } catch (e) {
    postMessage({ id, error: String(e.message ?? e) });
  }
};

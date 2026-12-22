// Runs the recognition off the main thread, so that the page stays responsive.
const wasm = fetch('omr_wasm.wasm')
  .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(`omr_wasm.wasm: ${r.status}`))))
  .then((bytes) => WebAssembly.instantiate(bytes));

/** `gray` is only sent for a new image; without it, the open image is read again with other corrections. */
onmessage = async ({ data: { id, gray, width, height, edits } }) => {
  try {
    const { page_input: input, page_open: open, page_run: run, page_result: result, memory } = (await wasm).instance.exports;
    const start = performance.now();
    const send = (bytes) => {
      // Making room can replace the buffer, so it is only read afterwards.
      const address = input(bytes.length);
      new Uint8Array(memory.buffer, address, bytes.length).set(bytes);
    };
    if (gray) {
      send(gray);
      open(width, height);
    }
    send(new TextEncoder().encode(JSON.stringify(edits)));
    const length = run();
    const page = JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, result(), length)));
    postMessage({ id, page, error: page.error, ms: performance.now() - start });
  } catch (e) {
    postMessage({ id, error: String(e.message ?? e) });
  }
};

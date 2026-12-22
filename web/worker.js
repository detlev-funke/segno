// Runs the recognition off the main thread, so that the page stays responsive.
const wasm = fetch('omr_wasm.wasm')
  .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(`omr_wasm.wasm: ${r.status}`))))
  .then((bytes) => WebAssembly.instantiate(bytes));

onmessage = async ({ data: { id, gray, width, height } }) => {
  try {
    const { pixels, run, result, memory } = (await wasm).instance.exports;
    const start = performance.now();
    // Making room can replace the buffer, so it is only read afterwards.
    const address = pixels(gray.length);
    new Uint8Array(memory.buffer, address, gray.length).set(gray);
    const length = run(width, height);
    const json = new TextDecoder().decode(new Uint8Array(memory.buffer, result(), length));
    postMessage({ id, page: JSON.parse(json), ms: performance.now() - start });
  } catch (e) {
    postMessage({ id, error: String(e.message ?? e) });
  }
};

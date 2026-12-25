// Draws the pages of PDF files. Loaded only once a PDF is opened, because it is larger than the recognition.
const wasm = fetch(new URL('./omr_pdf.wasm', import.meta.url))
  .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(`omr_pdf.wasm: ${r.status}`))))
  .then((bytes) => WebAssembly.instantiate(bytes));

/** With `file`, opens it and answers the number of `pages`. With `index`, answers that page in shades of gray. */
onmessage = async ({ data: { id, file, index } }) => {
  try {
    const pdf = (await wasm).instance.exports;
    const output = () => new Uint8Array(pdf.memory.buffer, pdf.pdf_output(), pdf.pdf_output_length());
    if (file) {
      const address = pdf.pdf_input(file.byteLength);
      new Uint8Array(pdf.memory.buffer, address, file.byteLength).set(new Uint8Array(file));
      const pages = pdf.pdf_open();
      postMessage(pages ? { id, pages } : { id, error: new TextDecoder().decode(output()) });
      return;
    }
    const width = pdf.pdf_page(index);
    if (!width) throw new Error('this page cannot be drawn');
    const gray = output().slice();
    postMessage({ id, index, gray, width, height: gray.length / width }, [gray.buffer]);
  } catch (e) {
    postMessage({ id, error: String(e.message ?? e) });
  }
};

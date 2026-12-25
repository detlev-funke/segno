// segno as a library: `recognize` reads the notes of images and PDF files, `<segno-editor>` also shows and corrects them.
import { createEditor } from './editor.js';
import { MARKUP, STYLE } from './template.js';

export { recognize } from './engine.js';

/**
 * The editor as an element. Attributes:
 * - `no-open`: the website chooses the files, the user cannot
 * - `no-storage`: corrections are not kept in the storage of the browser
 * - `whole-page`: takes keys as well as dropped and pasted files from anywhere on the page
 *
 * What is inside of the element is shown at the start of its bar, or with `slot="after"` behind the button that opens files.
 * Its events are listed in `segno.d.ts`.
 */
export class SegnoEditor extends (globalThis.HTMLElement ?? Object) {
  #editor = null;

  #start() {
    if (this.#editor) return this.#editor;
    const root = this.shadowRoot ?? this.attachShadow({ mode: 'open' });
    root.innerHTML = `<style>${STYLE}</style>${MARKUP}`;
    this.#editor = createEditor(this, root);
    return this.#editor;
  }

  connectedCallback() {
    this.#start();
  }

  disconnectedCallback() {
    // An element that is only moved to another place goes on.
    queueMicrotask(() => {
      if (this.isConnected) return;
      this.#editor?.close();
      this.#editor = null;
    });
  }

  /** Opens a file, an address or a canvas, or several of them as the pages of one piece. */
  open(source, { name } = {}) {
    const many = Array.isArray(source) || source instanceof FileList;
    this.#start().open(many ? [...source] : [source], name);
  }

  /** Shows another page, counted from 0. */
  showPage(index) {
    this.#editor?.showPage(index);
  }

  /** Notes of the page that is shown, with all corrections; null while there are none. */
  get musicxml() {
    return this.#editor?.page?.musicxml ?? null;
  }

  /** Everything that was found on the page that is shown. */
  get page() {
    return this.#editor?.page ?? null;
  }

  get pageIndex() {
    return this.#editor?.index ?? 0;
  }

  get pageCount() {
    return this.#editor?.count ?? 0;
  }

  /** Reads all pages that are still missing and promises the notes of the whole piece. */
  async wholePiece() {
    if (!this.#editor) throw new Error('No page is open.');
    return this.#editor.wholePiece();
  }
}

if (globalThis.customElements && !customElements.get('segno-editor')) customElements.define('segno-editor', SegnoEditor);

/** What the browser can draw or load: a file, an address, a canvas, … */
export type Source = Blob | string | URL | ImageBitmapSource;

/** Something that was found on a page. All positions are in pixels of the upright image. */
export interface Found {
  x: number;
  y: number;
  /** Index in `Page.staves` */
  staff: number;
  /** How certain the recognition is, from 0 to 100 */
  sure: number;
  /** Set or changed by hand */
  manual?: boolean;
}

export interface Timed extends Found {
  /** Counted from 0 in each staff */
  measure: number;
  /** 1 whole, 2 half, 4 quarter, … */
  value: number;
  dots: number;
  triplet: boolean;
}

export interface Note extends Timed {
  /** Steps of the scale from C0, so that 28 is C4 */
  pitch: number;
  /** -1 flat, 0 natural, 1 sharp */
  alter: number;
  /** Notes of a chord have the same number. */
  chord: number;
}

/** A measure whose notes do not add up */
export interface Doubt {
  staff: number;
  measure: number;
  /** Duration of its notes in 768ths of a whole note */
  sum: number;
}

/** One page. It has more lists than described here, which can still change between versions; the MusicXML has everything. */
export interface Page {
  musicxml: string;
  notes: Note[];
  rests: Timed[];
  measures: Doubt[];
  staves: { system: number; clef: string; key: number; sure: number }[];
  lyrics: (Found & { text: string; verse: number })[];
  chords: (Found & { text: string })[];
  [list: string]: unknown;
}

export interface Options {
  /** Is called at the start and after each page. */
  onProgress?(progress: { read: number; count: number }): void;
  /** Stops the recognition; the promise is then rejected with the reason of the signal. */
  signal?: AbortSignal;
}

/** Reads the notes without showing anything. Several images are the pages of one piece, a PDF has its own pages. */
export function recognize(source: Source | Source[] | FileList, options?: Options): Promise<{ musicxml: string; pages: Page[] }>;

/**
 * Opens the editor on top of the website and answers the corrected notes, or null if the user cancels. Without a source, the
 * user opens a file there.
 */
export function edit(source?: Source | Source[] | FileList, options?: { name?: string }): Promise<{ musicxml: string; name: string } | null>;

export interface SegnoEventMap {
  /** A piece is being opened, by the user or by the website. */
  'segno-open': CustomEvent<{ name: string }>;
  /** A page was read: at first, and again after each correction. */
  'segno-result': CustomEvent<{ musicxml: string; page: Page; index: number; count: number; corrected: boolean }>;
  /** A file could not be opened or read. */
  'segno-error': CustomEvent<{ message: string }>;
  /** The user wants to download the notes. After `preventDefault()` the website takes them instead. */
  'segno-download': CustomEvent<{ musicxml: string; name: string }>;
}

/** `<segno-editor>`. Attributes: `no-open`, `no-storage`, `whole-page` */
export class SegnoEditor extends HTMLElement {
  /** `name`: used for the download; by default that of the first file */
  open(source: Source | Source[] | FileList, options?: { name?: string }): void;
  /** Counted from 0 */
  showPage(index: number): void;
  /** Notes of the page that is shown, with all corrections */
  readonly musicxml: string | null;
  readonly page: Page | null;
  readonly pageIndex: number;
  readonly pageCount: number;
  /** Reads the pages that are still missing and answers the notes of the whole piece as MusicXML. */
  wholePiece(): Promise<string>;
  addEventListener<K extends keyof SegnoEventMap>(type: K, listener: (event: SegnoEventMap[K]) => void, options?: boolean | AddEventListenerOptions): void;
  addEventListener(type: string, listener: EventListenerOrEventListenerObject, options?: boolean | AddEventListenerOptions): void;
}

declare global {
  interface HTMLElementTagNameMap {
    'segno-editor': SegnoEditor;
  }
}

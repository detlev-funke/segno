/** What the browser can draw or load: a file, an address, a canvas, … */
export type Source = Blob | string | URL | ImageBitmapSource;

/** Something that was found on a page. All positions are in pixels of the page that was read, see `Page`. */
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
  /** Middle of the first dot in pixels, if its place was found */
  dot: [number, number] | null;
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

export type Corner = [x: number, y: number];

/** One page. It has more lists than described here, which can still change between versions; the MusicXML has everything. */
export interface Page {
  musicxml: string;
  /** Size of the page that was read, upright, in pixels */
  width: number;
  height: number;
  /** Which of the images it is from, counted from 0; in a PDF, its page. A photo can show two pages. */
  image: number;
  /** Where it is on that image, in its pixels: top left, top right, bottom right and bottom left corner of the upright page */
  corners: [Corner, Corner, Corner, Corner];
  notes: Note[];
  rests: Timed[];
  measures: Doubt[];
  /** `clef`: letter and line, such as "G2"; "G2-1" with a small 8 below it, for notes that sound an octave lower */
  staves: { system: number; clef: string; key: number; sure: number; single: boolean }[];
  /**
   * `number`: that of the verse, if it is printed in front of the syllable, such as "1." or "1.–3."
   * `line`: left and right end of the line behind it, x and y each, which shows how long it is held
   */
  lyrics: (Found & { text: string; verse: number; number: { text: string; x: number; y: number; w: number } | null; line: [number, number, number, number] | null })[];
  chords: (Found & { text: string })[];
  /** Text that is not sung, one entry for each line. `verse`: number of a further verse below the staves, `name`: that of a voice or an instrument in front of its staff */
  texts: (Omit<Found, 'staff'> & { text: string; kind: 'title' | 'subtitle' | 'composer' | 'lyricist' | 'arranger' | 'rights' | 'verse' | 'name' | 'other'; verse: number | null })[];
  /** From these texts, or as the user has typed them; empty if there is nothing. `parts`: names of the instruments, with one line for each voice */
  titles: { title: string; composer: string; lyricist: string; arranger: string; parts: string[] };
  [list: string]: unknown;
}

export interface Options {
  /** Is called at the start and after each page. `count` grows if a photo shows two pages. */
  onProgress?(progress: { read: number; count: number }): void;
  /** Stops the recognition; the promise is then rejected with the reason of the signal. */
  signal?: AbortSignal;
  /** Find the pages in photos and cut them out; true by default. If false, every image is one page. */
  crop?: boolean;
  /** Read the title, who wrote it, further verses and other text around the staves as well; true by default. Without them it is faster. */
  texts?: boolean;
}

/** Reads the notes without showing anything. Several images are the pages of one piece, a PDF has its own pages. */
export function recognize(source: Source | Source[] | FileList, options?: Options): Promise<{ musicxml: string; pages: Page[] }>;

/** Where a place on a page is on its image, in the pixels of the image. */
export function onImage(page: Pick<Page, 'width' | 'height' | 'corners'>, x: number, y: number): [x: number, y: number];

/**
 * Opens the editor on top of the website and answers the corrected notes, or null if the user cancels. Without a source, the
 * user opens a file there.
 */
export function edit(source?: Source | Source[] | FileList, options?: { name?: string; crop?: boolean }): Promise<{ musicxml: string; name: string } | null>;

export interface SegnoEventMap {
  /** A piece is being opened, by the user or by the website. */
  'segno-open': CustomEvent<{ name: string }>;
  /**
   * A page was read: at first, again when its title and other texts are known, and after each correction. `texts`: whether they
   * are in this result.
   */
  'segno-result': CustomEvent<{ musicxml: string; page: Page; index: number; count: number; corrected: boolean; texts: boolean }>;
  /** A file could not be opened or read. */
  'segno-error': CustomEvent<{ message: string }>;
  /** The user wants to download the notes. After `preventDefault()` the website takes them instead. */
  'segno-download': CustomEvent<{ musicxml: string; name: string }>;
}

/** `<segno-editor>`. Attributes: `no-open`, `no-storage`, `no-crop`, `whole-page` */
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

// Engraves MusicXML with Verovio, off the main thread and only loaded when it is needed.
import createVerovioModule from './verovio/verovio-module.mjs';
import { VerovioToolkit } from './verovio/verovio.mjs';

const toolkit = createVerovioModule().then((module) => new VerovioToolkit(module));

/**
 * Leaves out the staves that do not play in a system. Verovio does that for all staves that only rest, so an invisible
 * clef is added to those that are printed.
 */
function condensed(mei) {
  /** Clef of each staff at this place. */
  const clefs = {};
  let staff;
  return mei
    .replace('<scoreDef', '<scoreDef optimize="true"')
    .replace(/<(staffDef|staff|clef|mRest)\b([^>]*)>/g, (all, tag, attributes) => {
      if (tag.startsWith('staff')) staff = /\bn="(\d+)"/.exec(attributes)?.[1] ?? staff;
      if (tag === 'clef') clefs[staff] = (attributes.match(/\b(shape|line|dis|dis\.place)="[^"]*"/g) ?? []).join(' ');
      return tag === 'mRest' ? `${all}<clef visible="false" ${clefs[staff]}/>` : all;
    });
}

onmessage = async ({ data: { id, musicxml } }) => {
  try {
    const tk = await toolkit;
    tk.setOptions({ breaks: 'encoded', condense: 'none', pageWidth: 2100, pageHeight: 60000, adjustPageHeight: true, scale: 100, header: 'auto', footer: 'none', svgViewBox: true, svgAdditionalAttribute: ['arpeg@plist', 'slur@startid', 'slur@endid', 'tie@startid', 'tie@endid', 'verse@n', 'harm@staff', 'harm@tstamp', 'dir@staff', 'dir@tstamp', 'artic@artic', 'fermata@startid', 'trill@startid', 'fing@startid'] });
    // Verovio prints added notes of a chord symbol even if they are hidden because its text contains them.
    if (!tk.loadData(musicxml.replace(/<degree print-object="no">.*?<\/degree>/g, ''))) throw new Error('Verovio could not read the notes');
    if (/<staff-details [^>]*print-object="no"/.test(musicxml)) {
      const mei = condensed(tk.getMEI());
      tk.setOptions({ condense: 'encoded', condenseFirstPage: true, condenseNotLastSystem: false });
      if (!tk.loadData(mei)) throw new Error('Verovio could not leave out the empty staves');
    }
    const svg = Array.from({ length: tk.getPageCount() }, (_, i) => tk.renderToSVG(i + 1));
    postMessage({ id, xml: musicxml, svg: svg.join('') });
  } catch (e) {
    postMessage({ id, xml: musicxml, error: String(e.message ?? e) });
  }
};

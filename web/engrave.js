// Engraves MusicXML with Verovio, off the main thread and only loaded when it is needed.
import createVerovioModule from './verovio/verovio-module.mjs';
import { VerovioToolkit } from './verovio/verovio.mjs';

const toolkit = createVerovioModule().then((module) => new VerovioToolkit(module));

onmessage = async ({ data: { id, musicxml } }) => {
  try {
    const tk = await toolkit;
    tk.setOptions({ breaks: 'encoded', pageWidth: 2100, pageHeight: 60000, adjustPageHeight: true, scale: 100, header: 'auto', footer: 'none', svgViewBox: true, svgAdditionalAttribute: ['slur@startid', 'slur@endid', 'tie@startid', 'tie@endid', 'verse@n', 'harm@staff', 'harm@tstamp', 'dir@staff', 'dir@tstamp'] });
    // Verovio prints added notes of a chord symbol even if they are hidden because its text contains them.
    if (!tk.loadData(musicxml.replace(/<degree print-object="no">.*?<\/degree>/g, ''))) throw new Error('Verovio could not read the notes');
    const svg = Array.from({ length: tk.getPageCount() }, (_, i) => tk.renderToSVG(i + 1));
    postMessage({ id, xml: musicxml, svg: svg.join('') });
  } catch (e) {
    postMessage({ id, xml: musicxml, error: String(e.message ?? e) });
  }
};

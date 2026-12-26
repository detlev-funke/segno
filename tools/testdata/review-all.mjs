// Draws recognized pages like the app does in its combined view, one line of SVG for each JSON file.
import { readFileSync } from 'node:fs';
import { notation } from '../../web/notation.js';

for (const path of process.argv.slice(2)) console.log(notation(JSON.parse(readFileSync(path, 'utf8')), { inPlace: true }).replaceAll('\n', ' '));

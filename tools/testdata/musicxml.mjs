// Deterministic generator for pseudo-random MusicXML pieces with correct measures.

/** Small PRNG (mulberry32) that keeps the fixtures reproducible. */
export function rng(seed) {
  let a = seed >>> 0;
  const next = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  return {
    next,
    int: (lo, hi) => lo + Math.floor(next() * (hi - lo + 1)),
    pick: (xs) => xs[Math.floor(next() * xs.length)],
    chance: (p) => next() < p,
  };
}

const STEPS = ['C', 'D', 'E', 'F', 'G', 'A', 'B'];
const DIVISIONS = 4; // Sixteenth resolution

// Rhythm cells: [duration in divisions, note type, dots]
const Q = [4, 'quarter', 0];
const E = [2, 'eighth', 0];
const S = [1, '16th', 0];
const H = [8, 'half', 0];
const DQ = [6, 'quarter', 1];
const DE = [3, 'eighth', 1];
const W = [16, 'whole', 0];
const DH = [12, 'half', 1];
const CELLS = {
  simple: [[Q], [Q], [E, E], [H], [DQ, E], [E, E]],
  dense: [[E, E], [S, S, S, S], [DE, S], [E, S, S], [S, S, E], [Q]],
  long: [[H], [Q], [W], [DH], [Q]],
  // Single short notes get flags
  mixed: [[Q], [Q], [H], [E], [E], [S], [DQ], [DE], [W], [E, E], [DE, S], [S, S, E]],
};
const FIFTHS = ['F', 'C', 'G', 'D', 'A', 'E', 'B'];
const total = (cell) => cell.reduce((s, n) => s + n[0], 0);

function fillMeasure(r, len, style) {
  const cells = [];
  let left = len;
  while (left > 0) {
    const fits = CELLS[style].filter((c) => total(c) <= left);
    const cell = r.pick(fits);
    cells.push(cell);
    left -= total(cell);
  }
  return cells;
}

const BEAMS = { eighth: 1, '16th': 2 };

function beamTags(cell, i) {
  // Beams within a cell; single eighths (e.g. after a dotted quarter) get flags.
  const n = (k) => (k >= 0 && k < cell.length ? (BEAMS[cell[k][1]] ?? 0) : 0);
  let out = '';
  for (let level = 1; level <= n(i); level++) {
    const before = n(i - 1) >= level;
    const after = n(i + 1) >= level;
    const connected = n(i - 1) > 0 || n(i + 1) > 0;
    let v = null;
    if (before && after) v = 'continue';
    else if (before) v = 'end';
    else if (after) v = 'begin';
    else if (level > 1 && connected) v = n(i - 1) > 0 ? 'backward hook' : 'forward hook';
    if (v) out += `<beam number="${level}">${v}</beam>`;
  }
  return out;
}

const SYLLABLES = ['la', 'ri', 'do', 'sol', 'mein', 'Herz', 'und', 'Licht', 'der', 'Mai', 'ist', 'nun'];

/**
 * opts: { title, seed, measures, bars: { measure: 'double' | 'repeat-start' | 'repeat-end' }, dynamics: { measure: 'mf' }, beats, beatType, fifths, parts: [{ name, staves: [{ clef, low, high, style, chords, rests: probability }], lyrics }] }
 * low/high are diatonic steps (octave * 7 + step).
 */
export function makeScore(opts) {
  let accidentals = 0;
  const inKey = opts.fifths < 0 ? FIFTHS.slice(opts.fifths) : FIFTHS.slice(0, opts.fifths);
  const r = rng(opts.seed);
  const measureLen = (opts.beats * 4 * DIVISIONS) / opts.beatType;
  const parts = opts.parts.map((part, pi) => {
    const pos = part.staves.map((s) => Math.round((s.low + s.high) / 2));
    let xml = '';
    for (let m = 1; m <= opts.measures; m++) {
      xml += `<measure number="${m}">`;
      const bar = opts.bars?.[m];
      if (bar === 'repeat-start') xml += '<barline location="left"><bar-style>heavy-light</bar-style><repeat direction="forward"/></barline>';
      if (m === 1) {
        xml += `<attributes><divisions>${DIVISIONS}</divisions><key><fifths>${opts.fifths}</fifths></key>`;
        xml += `<time><beats>${opts.beats}</beats><beat-type>${opts.beatType}</beat-type></time>`;
        if (part.staves.length > 1) xml += `<staves>${part.staves.length}</staves>`;
        part.staves.forEach((s, i) => {
          const [sign, line] = { G: ['G', 2], F: ['F', 4], C: ['C', 3] }[s.clef];
          xml += `<clef number="${i + 1}"><sign>${sign}</sign><line>${line}</line></clef>`;
        });
        xml += '</attributes>';
      }
      const dynamic = pi === 0 && opts.dynamics?.[m];
      if (dynamic) xml += `<direction placement="below"><direction-type><dynamics><${dynamic}/></dynamics></direction-type><staff>1</staff></direction>`;
      part.staves.forEach((s, si) => {
        // Printed accidentals are valid until the end of the measure.
        const altered = new Map();
        const sounding = (d) => altered.get(d) ?? (inKey.includes(STEPS[d % 7]) ? Math.sign(opts.fifths) : 0);
        if (si > 0) xml += `<backup><duration>${measureLen}</duration></backup>`;
        for (const cell of fillMeasure(r, measureLen, s.style)) {
          cell.forEach((note, i) => {
            const [dur, type, dots] = note;
            const tail =
              `<duration>${dur}</duration><voice>${si + 1}</voice><type>${type}</type>` + '<dot/>'.repeat(dots);
            if (cell.length === 1 && r.chance(s.rests ?? 0.12)) {
              xml += `<note><rest/>${tail}<staff>${si + 1}</staff></note>`;
              return;
            }
            pos[si] = Math.max(s.low, Math.min(s.high, pos[si] + r.pick([-3, -2, -1, -1, 1, 1, 2, 3])));
            const alter = r.chance(0.08) ? r.pick([-1, 1]) : null;
            // Every third one is a natural; counting keeps the random sequence as it is.
            const natural = alter !== null && ++accidentals % 3 === 0;
            const name = natural ? 'natural' : alter > 0 ? 'sharp' : 'flat';
            const accidental = alter === null ? '' : `<accidental>${name}</accidental>`;
            if (alter !== null) altered.set(pos[si], natural ? 0 : alter);
            const pitch = (d) =>
              `<pitch><step>${STEPS[d % 7]}</step>${sounding(d) ? `<alter>${sounding(d)}</alter>` : ''}<octave>${Math.floor(d / 7)}</octave></pitch>`;
            const lyric =
              part.lyrics && si === 0
                ? `<lyric><syllabic>single</syllabic><text>${r.pick(SYLLABLES)}</text></lyric>`
                : '';
            xml += `<note>${pitch(pos[si])}${tail}${accidental}<staff>${si + 1}</staff>${beamTags(cell, i)}${lyric}</note>`;
            if (s.chords && r.chance(0.5)) {
              for (const d of r.pick([[2], [2, 4], [4]])) {
                xml += `<note><chord/>${pitch(pos[si] + d)}${tail}<staff>${si + 1}</staff></note>`;
              }
            }
          });
        }
      });
      if (m === opts.measures) xml += '<barline location="right"><bar-style>light-heavy</bar-style></barline>';
      if (bar === 'double') xml += '<barline location="right"><bar-style>light-light</bar-style></barline>';
      if (bar === 'repeat-end') xml += '<barline location="right"><bar-style>light-heavy</bar-style><repeat direction="backward"/></barline>';
      xml += '</measure>\n';
    }
    return { id: `P${pi + 1}`, name: part.name, xml };
  });
  return `<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
<work><work-title>${opts.title}</work-title></work>
<part-list>${parts.map((p) => `<score-part id="${p.id}"><part-name>${p.name}</part-name></score-part>`).join('')}</part-list>
${parts.map((p) => `<part id="${p.id}">\n${p.xml}</part>`).join('\n')}
</score-partwise>
`;
}

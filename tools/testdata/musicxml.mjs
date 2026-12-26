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

/** The slur between grace notes and the note that they lead to. */
const GRACE_SLUR = Object.fromEntries(['start', 'stop'].map((t) => [t, `<notations><slur type="${t}" number="6"/></notations>`]));

const SYLLABLES = ['la', 'ri', 'do', 'sol', 'mein', 'Herz', 'und', 'Licht', 'der', 'Mai', 'ist', 'nun'];

/** Values of the grace notes before a note, and how often each group occurs. With the first ones, the stem has a slash. */
const GRACES = [
  { types: ['eighth'], slash: true },
  { types: ['eighth'], slash: true },
  { types: ['eighth'], slash: false },
  { types: ['16th', '16th'], slash: false },
  { types: ['16th', '16th', '16th'], slash: false },
];

/** Decides on slurs and fills in the places of ties and slurs. `dashed`: for each staff, how many of them are dashed. */
function withCurves(xml, struck, c, dashed) {
  const line = rng(5);
  const slurs = new Map();
  struck.forEach((notes, si) => {
    for (let i = 0; i < notes.length; i++) {
      if (!notes[i] || !c.chance(0.35)) continue;
      let end = i + c.pick([1, 1, 2, 3, 3, 4, 6]);
      end = Math.min(end, notes.length - 1);
      const rest = notes.slice(i, end + 1).indexOf(null);
      if (rest >= 0) end = i + rest - 1;
      if (end === i) continue;
      // Between two neighbors of the same pitch, it would mean a tie.
      if (end === i + 1 && notes[i].steps.some((d) => notes[end].steps.includes(d))) continue;
      const add = (note, type, look = '') => slurs.set(note.id, `${slurs.get(note.id) ?? ''}<slur type="${type}" number="${si + 1}"${look}/>`);
      add(notes[i], 'start', dashed[si] && line.chance(dashed[si]) ? ' line-type="dashed"' : '');
      add(notes[end], 'stop');
      // The next one can start on the last note of this one.
      i = end - 1;
    }
  });
  const byId = new Map(struck.flat().filter(Boolean).map((n) => [n.id, n]));
  return xml.replace(/\{([tn])(\d+)\.(\d+)\}/g, (_, what, id, k) => {
    const note = byId.get(Number(id));
    const types = [note.stop && 'stop', note.tied && 'start'].filter(Boolean);
    if (what === 't') return types.map((t) => `<tie type="${t}"/>`).join('');
    const all = types.map((t) => `<tied type="${t}"/>`).join('') + (k === '0' ? (slurs.get(note.id) ?? '') : '');
    return all && `<notations>${all}</notations>`;
    // Verovio only reads the first notations of a note.
  }).replaceAll('</notations><notations><arpeggiate/>', '<arpeggiate/>');
}

/** Articulations of one note, some more often than others. */
const MARKS = [['staccato'], ['staccato'], ['accent'], ['accent'], ['tenuto'], ['strong-accent'], ['fermata'], ['staccato', 'accent']];

function articulations(marks) {
  const inner = marks.filter((m) => m !== 'fermata').map((m) => `<${m}/>`).join('');
  return `<notations>${inner ? `<articulations>${inner}</articulations>` : '<fermata/>'}</notations>`;
}

/** Digits for the fingers of a chord, a higher one for a higher note. */
function fingers(random, count) {
  const digits = [1, 2, 3, 4, 5];
  while (digits.length > count) digits.splice(random.pick(digits.map((_, i) => i)), 1);
  return digits;
}

/** Kinds of the endings of chord symbols in MusicXML, with the notes that are added to them. */
const KINDS = {
  '': ['major'],
  m: ['minor'],
  7: ['dominant'],
  m7: ['minor-seventh'],
  maj7: ['major-seventh'],
  sus4: ['suspended-fourth'],
  add9: ['major', 9],
  dim: ['diminished'],
  6: ['major-sixth'],
};

/** Chord symbol such as `F♯m7/E`. */
function harmonyXml(symbol) {
  const [, root, ending, bass] = /^([A-G][♯♭]?)([^/]*)(?:\/(.*))?$/.exec(symbol);
  const [kind, added] = KINDS[ending];
  const note = (tag, [step, sign]) =>
    `<${tag}><${tag}-step>${step}</${tag}-step>${sign ? `<${tag}-alter>${sign === '♯' ? 1 : -1}</${tag}-alter>` : ''}</${tag}>`;
  const degree = added ? `<degree print-object="no"><degree-value>${added}</degree-value><degree-alter>0</degree-alter><degree-type>add</degree-type></degree>` : '';
  return `<harmony>${note('root', root)}<kind text="${ending}">${kind}</kind>${bass ? note('bass', bass) : ''}${degree}</harmony>`;
}

/**
 * `keys` are other keys from a measure on, `breaks` the measures that begin a new line or page. `endings` are brackets above
 * measures: [first, last, numbers, 'stop' | 'discontinue'], and `signs` signs and words for jumps.
 * A part is `absent` in some measures, [first, last] each.
 * With `curves`, a staff has ties and slurs, with `symbols`, a part has these chord symbols above it. `wedges` are hairpins of one measure each.
 * opts: { title, seed, measures, bars: { measure: 'double' | 'repeat-start' | 'repeat-end' }, dynamics: { measure: 'mf' }, wedges: { measure: 'crescendo' | 'diminuendo' }, keys: { measure: fifths }, breaks: { measure: 'system' | 'page' }, endings, signs: { measure: 'segno' | 'coda' | 'tocoda' | 'D.S. al Coda' | ... }, beats, beatType, fifths, parts: [{ name, absent, staves: [{ clef, size: percent, low, high, style, chords, curves, rests: probability, breaths: probability, graces: probability, marks: probability, arpeggios: probability, dashed: probability, octaves: [first measure, last measure, 1 for up or -1 for down][] }], lyrics, symbols }] }
 * low/high are diatonic steps (octave * 7 + step).
 */
export function makeScore(opts) {
  let accidentals = 0;
  const signs = (fifths) => (fifths < 0 ? FIFTHS.slice(fifths) : FIFTHS.slice(0, fifths));
  const r = rng(opts.seed);
  // Separate, so that the notes do not depend on the curves.
  const c = rng(opts.seed + 100);
  const b = rng(opts.seed + 200);
  const marked = rng(opts.seed + 400);
  const h = rng(opts.seed + 300);
  const w = rng(opts.seed + 500);
  const g = rng(opts.seed + 300);
  const f = rng(opts.seed + 600);
  const measureLen = (opts.beats * 4 * DIVISIONS) / opts.beatType;
  const parts = opts.parts.map((part, pi) => {
    const pos = part.staves.map((s) => Math.round((s.low + s.high) / 2));
    /** Struck notes of each staff in order, null for a rest: { id, steps, alters, tied: number of tied notes }. */
    const struck = part.staves.map(() => []);
    let ids = 0;
    let xml = '';
    let fifths = opts.fifths;
    for (let m = 1; m <= opts.measures; m++) {
      xml += `<measure number="${m}">`;
      const bar = opts.bars?.[m];
      if (opts.breaks?.[m]) xml += `<print new-${opts.breaks[m]}="yes"/>`;
      const ending = (type) => {
        const own = opts.endings?.find((e) => (type === 'start' ? e[0] : e[1]) === m);
        return own ? `<ending number="${own[2]}" type="${type === 'start' ? type : own[3]}"/>` : '';
      };
      if (bar === 'repeat-start') xml += '<barline location="left"><bar-style>heavy-light</bar-style><repeat direction="forward"/></barline>';
      if (ending('start')) xml += `<barline location="left">${ending('start')}</barline>`;
      fifths = opts.keys?.[m] ?? fifths;
      const inKey = signs(fifths);
      if (m > 1 && opts.keys?.[m] !== undefined) xml += `<attributes><key><fifths>${fifths}</fifths></key></attributes>`;
      const mark = pi === 0 && opts.signs?.[m];
      const above = (content, offset = 0) => `<direction placement="above"><direction-type>${content}</direction-type>${offset ? `<offset>${offset}</offset>` : ''}<staff>1</staff></direction>`;
      if (mark === 'segno' || mark === 'coda') xml += above(`<${mark}/>`);
      if (m === 1) {
        xml += `<attributes><divisions>${DIVISIONS}</divisions><key><fifths>${opts.fifths}</fifths></key>`;
        xml += `<time><beats>${opts.beats}</beats><beat-type>${opts.beatType}</beat-type></time>`;
        if (part.staves.length > 1) xml += `<staves>${part.staves.length}</staves>`;
        part.staves.forEach((s, i) => {
          const [sign, line] = { G: ['G', 2], F: ['F', 4], C: ['C', 3] }[s.clef];
          xml += `<clef number="${i + 1}"><sign>${sign}</sign><line>${line}</line></clef>`;
        });
        part.staves.forEach((s, i) => {
          if (s.size) xml += `<staff-details number="${i + 1}"><staff-size>${s.size}</staff-size></staff-details>`;
        });
        xml += '</attributes>';
      }
      const dynamic = pi === 0 && opts.dynamics?.[m];
      if (dynamic) xml += `<direction placement="below"><direction-type><dynamics><${dynamic}/></dynamics></direction-type><staff>1</staff></direction>`;
      const wedge = pi === 0 && opts.wedges?.[m];
      const direction = (type) => `<direction placement="below"><direction-type><wedge type="${type}"/></direction-type><staff>1</staff></direction>`;
      if (wedge) xml += direction(wedge);
      part.staves.forEach((s, si) => {
        // Printed accidentals are valid until the end of the measure.
        const altered = new Map();
        const sounding = (d) => altered.get(d) ?? (inKey.includes(STEPS[d % 7]) ? Math.sign(fifths) : 0);
        if (si > 0) xml += `<backup><duration>${measureLen}</duration></backup>`;
        let time = 0;
        const line = s.octaves?.find(([from, to]) => from <= m && m <= to);
        const shift = (type) => `<direction placement="${line[2] > 0 ? 'above' : 'below'}"><direction-type><octave-shift type="${type}" size="8" number="${si + 1}"/></direction-type><staff>${si + 1}</staff></direction>`;
        // The notes are printed lower than they sound, or higher.
        if (line?.[0] === m) xml += shift(line[2] > 0 ? 'down' : 'up');
        if (part.absent?.some(([from, to]) => from <= m && m <= to)) {
          xml += `<note><rest measure="yes"/><duration>${measureLen}</duration><voice>${si + 1}</voice><staff>${si + 1}</staff></note>`;
          struck[si].push(null);
          return;
        }
        /** Grace notes that lead to a note from below or above, with a slur. */
        const graceNotes = (to, staff) => {
          const { types, slash } = g.pick(GRACES);
          const from = g.pick([-1, 1]);
          return types
            .map((type, i) => {
              const d = to + from * (types.length - i);
              const sharp = types.length === 1 && g.chance(0.15) && sounding(d) === 0;
              if (sharp) altered.set(d, 1);
              const alter = sounding(d) ? `<alter>${sounding(d)}</alter>` : '';
              const pitch = `<pitch><step>${STEPS[d % 7]}</step>${alter}<octave>${Math.floor(d / 7)}</octave></pitch>`;
              const beam = types.length === 1 ? '' : beamTags(types.map((t) => [1, t]), i);
              return `<note><grace${slash ? ' slash="yes"' : ''}/>${pitch}<voice>${staff + 1}</voice><type>${type}</type>${sharp ? '<accidental>sharp</accidental>' : ''}<stem>up</stem><staff>${staff + 1}</staff>${beam}${i ? '' : GRACE_SLUR.start}</note>`;
            })
            .join('');
        };
        for (const cell of fillMeasure(r, measureLen, s.style)) {
          cell.forEach((note, i) => {
            const [dur, type, dots] = note;
            // One or two chord symbols in each measure
            if (part.symbols && si === 0 && (time === 0 || (2 * time === measureLen && h.chance(0.6)))) xml += harmonyXml(h.pick(part.symbols));
            time += dur;
            const tail =
              `<duration>${dur}</duration><voice>${si + 1}</voice><type>${type}</type>` + '<dot/>'.repeat(dots);
            if (cell.length === 1 && r.chance(s.rests ?? 0.12)) {
              xml += `<note><rest/>${tail}<staff>${si + 1}</staff></note>`;
              struck[si].push(null);
              return;
            }
            const previous = struck[si].at(-1);
            const again = s.curves && previous && c.chance(0.2) && previous.line === line && previous.steps.every((d, k) => sounding(d) === previous.alters[k]);
            const next = pos[si] + r.pick([-3, -2, -1, -1, 1, 1, 2, 3]);
            pos[si] = again ? previous.steps[0] : Math.max(s.low, Math.min(s.high, next));
            const altering = r.chance(0.08) ? r.pick([-1, 1]) : null;
            const alter = again ? null : altering;
            // Every third one is a natural; counting keeps the random sequence as it is.
            const natural = alter !== null && ++accidentals % 3 === 0;
            const name = natural ? 'natural' : alter > 0 ? 'sharp' : 'flat';
            const accidental = alter === null ? '' : `<accidental>${name}</accidental>`;
            if (alter !== null) altered.set(pos[si], natural ? 0 : alter);
            const pitch = (d) =>
              `<pitch><step>${STEPS[d % 7]}</step>${sounding(d) ? `<alter>${sounding(d)}</alter>` : ''}<octave>${Math.floor(d / 7) + (line?.[2] ?? 0)}</octave></pitch>`;
            const lyric =
              part.lyrics && si === 0
                ? `<lyric><syllabic>single</syllabic><text>${r.pick(SYLLABLES)}</text></lyric>`
                : '';
            const others = s.chords && r.chance(0.5) ? r.pick([[2], [2, 4], [4]]).map((d) => pos[si] + d) : [];
            const steps = again ? previous.steps : [pos[si], ...others];
            // Places for ties and slurs, which are only known at the end.
            const breath = s.breaths && b.chance(s.breaths) ? '<notations><articulations><breath-mark>comma</breath-mark></articulations></notations>' : '';
            const marks = s.marks && marked.chance(s.marks) ? articulations(marked.pick(MARKS)) : '';
            const id = ids++;
            const place = (what, k) => (s.curves ? `{${what}${id}.${k}}` : '');
            const arpeggio = steps.length > 1 && s.arpeggios && w.chance(s.arpeggios) && !again ? '<notations><arpeggiate/></notations>' : '';
            // Below the staff, Verovio puts the digits of a chord in the wrong order.
            const digits = s.fingers && f.chance(s.fingers) && (si === 0 || steps.length === 1) ? fingers(f, steps.length) : null;
            const finger = (k) => (digits ? `<notations><technical><fingering placement="${si === 0 ? 'above' : 'below'}">${digits[k]}</fingering></technical></notations>` : '');
            const graces = s.graces && g.chance(s.graces) ? graceNotes(steps[0], si) : null;
            if (graces) xml += graces;
            const timed = tail.replace('</duration>', (t) => t + '{}');
            steps.forEach((d, k) => {
              const own = timed.replace('{}', place('t', k));
              const first = k === 0;
              xml += `<note>${first ? '' : '<chord/>'}${pitch(d)}${own}${first ? accidental : ''}<staff>${si + 1}</staff>${first ? beamTags(cell, i) : ''}${place('n', k)}${finger(k)}${arpeggio}${first ? (graces ? GRACE_SLUR.stop : '') + breath + marks + lyric : ''}</note>`;
            });
            if (again) previous.tied = steps.length;
            struck[si].push({ id, steps, alters: steps.map(sounding), tied: 0, stop: again ? steps.length : 0, line });
          });
        }
        if (line?.[1] === m) xml += shift('stop');
      });
      if (wedge) xml += direction('stop');
      // Words are at the end of the measure.
      if (mark && !['segno', 'coda'].includes(mark)) xml += above(`<words font-style="italic">${mark === 'tocoda' ? 'To Coda' : mark}</words>`, (mark === 'tocoda' ? -2.5 : -1.5) * DIVISIONS);
      if (mark === 'tocoda') xml += above('<coda/>', -1);
      const style = { double: 'light-light', 'repeat-end': 'light-heavy' }[bar] ?? (m === opts.measures ? 'light-heavy' : null);
      const end = (style ? `<bar-style>${style}</bar-style>` : '') + ending('end') + (bar === 'repeat-end' ? '<repeat direction="backward"/>' : '');
      if (end) xml += `<barline location="right">${end}</barline>`;
      xml += '</measure>\n';
    }
    return { id: `P${pi + 1}`, name: part.name, xml: withCurves(xml, struck, c, part.staves.map((s) => s.dashed)) };
  });
  return `<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
<work><work-title>${opts.title}</work-title></work>
<part-list>${parts.map((p) => `<score-part id="${p.id}"><part-name>${p.name}</part-name></score-part>`).join('')}</part-list>
${parts.map((p) => `<part id="${p.id}">\n${p.xml}</part>`).join('\n')}
</score-partwise>
`;
}

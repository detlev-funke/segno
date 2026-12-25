// Translates the ground truth text format (see testdata/README.md) to MusicXML and validates it.

const TYPES = { 1: 'whole', 2: 'half', 4: 'quarter', 8: 'eighth', 16: '16th', 32: '32nd' };
export const DIVISIONS = 24; // per quarter; divisible by 3 for triplets
const SHARPS = ['F', 'C', 'G', 'D', 'A', 'E', 'B'];

const NOTE = /^(r|s|[a-g](?:bb|b|##|#|n)?\d~?(?:\+[a-g](?:bb|b|##|#|n)?\d~?)*)\/(\d+)(\.*)(.*)$/;

function parseNote(token) {
  const m = NOTE.exec(token);
  if (!m || !TYPES[m[2]]) throw new Error(`Unreadable note: ${token}`);
  const [, head, den, dots, tail] = m;
  let duration = (4 * DIVISIONS) / Number(den);
  duration = duration * 2 - duration / 2 ** dots.length;
  const note = {
    token, type: TYPES[den], dots: dots.length, duration,
    pitches: [], slurs: [], directions: [], beam: null, stem: null, fermata: false, arpeggio: false, cue: false, right: false, triplet: false,
    space: head === 's',
  };
  if (head !== 'r' && head !== 's') {
    note.pitches = head.split('+').map((p) => {
      const [, step, acc, octave, tie] = /^([a-g])(bb|b|##|#|n)?(\d)(~?)$/.exec(p);
      return {
        step: step.toUpperCase(),
        alter: { bb: -2, b: -1, '#': 1, '##': 2 }[acc] ?? 0,
        natural: acc === 'n',
        octave: Number(octave),
        tie: tie === '~',
      };
    });
  }
  const rest = tail.replace(/@(ppp|pp|p|mp|mf|fff|ff|f|sfz|sf)|([()])(\d)|([ud~^[\]<>|*&t!])/g, (_, dyn, paren, label, flag) => {
    if (dyn) note.directions.push(dyn);
    else if (paren) note.slurs.push({ start: paren === '(', label });
    else if (flag === 'u' || flag === 'd') note.stem = flag === 'u' ? 'up' : 'down';
    else if (flag === '~') note.pitches.forEach((p) => (p.tie = true));
    else if (flag === '^') note.fermata = true;
    else if (flag === '!') note.arpeggio = true;
    else if (flag === '*') note.cue = true;
    else if (flag === '&') note.right = true;
    else if (flag === 't') [note.triplet, note.duration] = [true, (note.duration * 2) / 3];
    else if (flag === '[' || flag === ']') note.beam = flag;
    else note.directions.push(flag);
    return '';
  });
  if (rest) throw new Error(`Unknown mark "${rest}" in ${token}`);
  return note;
}

export function parseTruth(text) {
  const score = { title: '', turn: 0, key: 0, beats: 4, beatType: 4, clefs: ['G'], systems: [], measures: [], lyrics: [] };
  let measure = null;
  let lyrics = null;
  for (const raw of text.split('\n')) {
    const line = raw.replace(/^\s*#.*$/, '').trim();
    if (!line) continue;
    let m;
    if (lyrics && (m = /^(\d+)\.\s+(.*)$/.exec(line))) {
      lyrics.verses.push({ number: m[1], bars: m[2].split('|').map((b) => b.trim().split(/\s+/).filter(Boolean)) });
    } else if ((m = /^(title|turn|key|time|clefs):\s*(.*)$/.exec(line))) {
      const v = m[2];
      if (m[1] === 'title') score.title = v;
      if (m[1] === 'turn') score.turn = Number(v);
      if (m[1] === 'key') [score.key, score.keyOnce] = [Number(v.split(/\s+/)[0]), v.endsWith(' first')];
      if (m[1] === 'clefs') score.clefs = v.split(/\s+/);
      if (m[1] === 'time') {
        const [frac, symbol] = v.split(/\s+/);
        [score.beats, score.beatType] = frac.split('/').map(Number);
        score.timeSymbol = symbol;
      }
    } else if ((m = /^system\s+(\d+)\s+(\d+)$/.exec(line))) {
      score.systems.push({ top: Number(m[1]), bottom: Number(m[2]), firstMeasure: score.measures.length });
    } else if ((m = /^bars\s+([\d ]+)$/.exec(line)) && score.systems.length) {
      score.systems.at(-1).bars = m[1].split(/\s+/).map(Number);
    } else if ((m = /^measure\s+(\S+)(.*)$/.exec(line))) {
      const flags = m[2].trim().split(/\s+/).filter(Boolean);
      measure = { name: m[1], flags, voices: [], system: score.systems.length - 1 };
      score.measures.push(measure);
    } else if ((m = /^([RL])(\d):\s*(.*)$/.exec(line)) && measure) {
      const staff = m[1] === 'R' ? 1 : 2;
      measure.voices.push({ staff, voice: (staff - 1) * 4 + Number(m[2]), notes: m[3].split(/\s+/).map(parseNote) });
    } else if ((m = /^rests\s+([\d ]+)$/.exec(line)) && measure) {
      // Where the rests of the measure are, if they cannot be found automatically
      measure.rests = m[1].split(/\s+/).map(Number);
    } else if ((m = /^lyrics\s+(\S+)$/.exec(line))) {
      lyrics = { from: m[1], verses: [] };
      score.lyrics.push(lyrics);
    } else {
      throw new Error(`Unreadable line: ${line}`);
    }
  }
  resolveTies(score);
  attachLyrics(score);
  return score;
}

/** Sets the end of each tie; the next note of the same voice must have the same pitch. */
function resolveTies(score) {
  const pending = new Map();
  for (const measure of score.measures) {
    for (const v of measure.voices) {
      for (const note of v.notes) {
        const open = pending.get(v.voice) ?? [];
        for (const p of open) {
          const same = note.pitches.find((q) => q.step === p.step && q.octave === p.octave && q.alter === p.alter);
          if (!same) throw new Error(`Measure ${measure.name}: tie on ${p.step}${p.octave} without a target note`);
          same.tieStop = true;
        }
        pending.set(v.voice, note.pitches.filter((p) => p.tie));
      }
    }
  }
}

/** Syllables belong to the struck (not tied) notes of the first voice. */
function attachLyrics(score) {
  for (const block of score.lyrics) {
    const start = score.measures.findIndex((m) => m.name === block.from);
    if (start < 0) throw new Error(`Lyrics: measure ${block.from} is missing`);
    for (const verse of block.verses) {
      let inWord = false;
      verse.bars.forEach((syllables, i) => {
        const measure = score.measures[start + i];
        const notes = measure.voices
          .find((v) => v.voice === 1)
          .notes.filter((n) => n.pitches.length && !n.pitches.some((p) => p.tieStop));
        if (notes.length !== syllables.length) {
          throw new Error(`Measure ${measure.name}, verse ${verse.number}: ${syllables.length} syllables for ${notes.length} notes`);
        }
        syllables.forEach((s, k) => {
          const more = s.endsWith('-');
          const syllabic = inWord ? (more ? 'middle' : 'end') : more ? 'begin' : 'single';
          if (s === '_') return; // The syllable before goes on.
          inWord = more;
          (notes[k].lyrics ??= []).push({ number: verse.number, syllabic, text: s.replace(/-$/, '') });
        });
      });
    }
  }
}

/** Checks measure sums, slurs and hairpins; returns readable messages. */
export function validate(score) {
  const problems = [];
  const full = (score.beats * 4 * DIVISIONS) / score.beatType;
  const slurs = new Set();
  let wedge = false;
  for (const m of score.measures) {
    const sums = m.voices.map((v) => v.notes.reduce((s, n) => s + n.duration, 0));
    // Secondary voices may end early (often printed without a rest), but must never be longer.
    if (sums.some((s, i) => s !== sums[0] && (m.voices[i].voice % 4 === 1 || s > sums[0]))) problems.push(`Measure ${m.name}: voices differ in length (${sums.map((s) => s / DIVISIONS)} quarters)`);
    if (m.flags.includes('partial') ? sums[0] >= full : sums[0] !== full) {
      problems.push(`Measure ${m.name}: ${sums[0] / DIVISIONS} instead of ${full / DIVISIONS} quarters`);
    }
    for (const n of m.voices.flatMap((v) => v.notes.map((n) => ({ n, staff: v.staff })))) {
      for (const s of n.n.slurs.filter((s) => !s.start)) {
        if (!slurs.delete(`${n.staff}/${s.label}`)) problems.push(`Measure ${m.name}: slur ${s.label} ends without a start`);
      }
      for (const s of n.n.slurs.filter((s) => s.start)) {
        if (slurs.has(`${n.staff}/${s.label}`)) problems.push(`Measure ${m.name}: slur ${s.label} started twice`);
        slurs.add(`${n.staff}/${s.label}`);
      }
    }
    for (const d of m.voices.flatMap((v) => v.notes.flatMap((n) => n.directions))) {
      if ('<>'.includes(d)) {
        if (wedge) problems.push(`Measure ${m.name}: hairpin starts before the previous one ends`);
        wedge = true;
      }
      if (d === '|') {
        if (!wedge) problems.push(`Measure ${m.name}: hairpin end without a start`);
        wedge = false;
      }
    }
  }
  if (slurs.size) problems.push(`Open slurs: ${[...slurs]}`);
  if (wedge) problems.push('Open hairpin at the end');
  return problems;
}

/** Stable id that also identifies the note in the re-engraving. */
export const noteId = (measure, voice, note, pitch) => `m${measure.name}-v${voice.voice}-n${note}-${pitch}`;

const esc = (s) => s.replaceAll('&', '&amp;').replaceAll('<', '&lt;');

function directionXml(d, staff) {
  const wedge = { '<': 'crescendo', '>': 'diminuendo', '|': 'stop' }[d];
  const body = wedge ? `<wedge type="${wedge}"/>` : `<dynamics><${d}/></dynamics>`;
  return `<direction placement="${staff === 1 ? 'above' : 'below'}"><direction-type>${body}</direction-type><staff>${staff}</staff></direction>`;
}

/** systemBreak: 'system' for the ground truth, 'page' for one page per system (review page). */
export function toMusicXml(score, { systemBreak = 'system' } = {}) {
  const inKey = new Set(score.key < 0 ? SHARPS.slice(score.key) : SHARPS.slice(0, score.key));
  const keyAlter = (step) => (inKey.has(step) ? Math.sign(score.key) : 0);
  let xml = '';
  score.measures.forEach((m, mi) => {
    const implicit = m.flags.includes('partial') ? ' implicit="yes"' : '';
    xml += `<measure number="${m.name}"${implicit}>\n`;
    if (mi > 0 && score.systems.some((s) => s.firstMeasure === mi)) xml += `<print new-${systemBreak}="yes"/>\n`;
    if (m.flags.includes('repeat-start')) {
      xml += '<barline location="left"><bar-style>heavy-light</bar-style><repeat direction="forward"/></barline>\n';
    }
    if (mi === 0) {
      const symbol = score.timeSymbol ? ` symbol="${score.timeSymbol}"` : '';
      xml += `<attributes><divisions>${DIVISIONS}</divisions><key><fifths>${score.key}</fifths></key>`;
      xml += `<time${symbol}><beats>${score.beats}</beats><beat-type>${score.beatType}</beat-type></time>`;
      xml += `<staves>${score.clefs.length}</staves>`;
      score.clefs.forEach((c, i) => {
        xml += `<clef number="${i + 1}"><sign>${c}</sign><line>${{ G: 2, F: 4, C: 3 }[c]}</line></clef>`;
      });
      xml += '</attributes>\n';
    }
    m.voices.forEach((v, vi) => {
      let triplets = 0;
      if (vi > 0) xml += `<backup><duration>${m.voices[vi - 1].notes.reduce((s, n) => s + n.duration, 0)}</duration></backup>\n`;
      let beamed = false;
      v.notes.forEach((n, ni) => {
        xml += n.directions.filter((d) => d !== '|').map((d) => directionXml(d, v.staff)).join('');
        const beam = n.beam === '[' ? 'begin' : n.beam === ']' ? 'end' : beamed ? 'continue' : null;
        beamed = n.beam === '[' || (beamed && n.beam !== ']');
        const tail = `<duration>${n.duration}</duration>`;
        const common = `<voice>${v.voice}</voice><type${n.cue ? ' size="cue"' : ''}>${n.type}</type>${'<dot/>'.repeat(n.dots)}`;
        // Always three notes of the same value so far
        const tuplet = n.triplet ? { 0: 'start', 2: 'stop' }[triplets++ % 3] : null;
        const ratio = n.triplet ? '<time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>' : '';
        if (n.space) {
          xml += `<forward>${tail}<voice>${v.voice}</voice><staff>${v.staff}</staff></forward>\n`;
        } else if (!n.pitches.length) {
          xml += `<note><rest/>${tail}${common}${ratio}<staff>${v.staff}</staff></note>\n`;
        }
        n.pitches.forEach((p, i) => {
          const accidental =
            p.natural ? 'natural' : p.alter !== keyAlter(p.step) ? { '-1': 'flat', 1: 'sharp', 2: 'double-sharp', '-2': 'flat-flat' }[p.alter] : null;
          if (!p.natural && p.alter === 0 && keyAlter(p.step) !== 0) {
            throw new Error(`Measure ${m.name}: ${p.step}${p.octave} contradicts the key, please write ${p.step.toLowerCase()}n or an accidental`);
          }
          let notations = '';
          if (p.tieStop) notations += '<tied type="stop"/>';
          if (p.tie) notations += '<tied type="start"/>';
          if (i === 0) {
            for (const s of [...n.slurs].sort((a, b) => a.start - b.start)) {
              const place = Number(s.label) % 2 ? 'above' : 'below';
              notations += `<slur type="${s.start ? 'start' : 'stop'}" number="${(v.staff - 1) * 4 + Number(s.label)}"${s.start ? ` placement="${place}"` : ''}/>`;
            }
            if (tuplet) notations += `<tuplet type="${tuplet}"/>`;
            if (n.fermata) notations += '<fermata type="upright"/>';
          }
          if (n.arpeggio) notations += '<arpeggiate/>';
          xml += `<note id="${noteId(m, v, ni, i)}"${n.right ? ' relative-x="15"' : ''}>${i ? '<chord/>' : ''}<pitch><step>${p.step}</step>${p.alter ? `<alter>${p.alter}</alter>` : ''}<octave>${p.octave}</octave></pitch>${tail}`;
          xml += (p.tieStop ? '<tie type="stop"/>' : '') + (p.tie ? '<tie type="start"/>' : '') + common;
          if (accidental) xml += `<accidental>${accidental}</accidental>`;
          xml += ratio;
          if (n.stem && n.type !== 'whole') xml += `<stem>${n.stem}</stem>`;
          xml += `<staff>${v.staff}</staff>`;
          if (beam && i === 0) xml += `<beam number="1">${beam}</beam>`;
          if (notations) xml += `<notations>${notations}</notations>`;
          if (i === 0) {
            for (const l of n.lyrics ?? []) {
              xml += `<lyric number="${l.number}"><syllabic>${l.syllabic}</syllabic><text>${esc(l.text)}</text></lyric>`;
            }
          }
          xml += '</note>\n';
        });
        xml += n.directions.filter((d) => d === '|').map((d) => directionXml(d, v.staff)).join('');
      });
    });
    const length = (v) => v.notes.reduce((s, n) => s + n.duration, 0);
    const missing = length(m.voices[0]) - length(m.voices.at(-1));
    if (missing > 0) xml += `<forward><duration>${missing}</duration></forward>\n`;
    if (m.flags.includes('repeat-end')) {
      xml += '<barline location="right"><bar-style>light-heavy</bar-style><repeat direction="backward"/></barline>\n';
    }
    const style = { double: 'light-light', final: 'light-heavy', open: 'none' };
    for (const f of Object.keys(style).filter((f) => m.flags.includes(f))) {
      xml += `<barline location="right"><bar-style>${style[f]}</bar-style></barline>\n`;
    }
    xml += '</measure>\n';
  });
  return `<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0">
<work><work-title>${esc(score.title)}</work-title></work>
<part-list><score-part id="P1"><part-name/></score-part></part-list>
<part id="P1">
${xml}</part>
</score-partwise>
`;
}

function keyAlter(score, step) {
  const inKey = score.key < 0 ? SHARPS.slice(score.key) : SHARPS.slice(0, score.key);
  return inKey.includes(step) ? Math.sign(score.key) : 0;
}

/** Accidental printed before the note, or undefined. */
function printedAccidental(score, p) {
  if (p.natural) return 'natural';
  return p.alter === keyAlter(score, p.step) ? undefined : { '-1': 'flat', 1: 'sharp' }[p.alter];
}

/** Signs of a key signature with their step above the middle line. */
function keySigns(key, clef) {
  const steps = key < 0 ? [0, 3, -1, 2, -2, 1, -3] : [4, 1, 5, 2, -1, 3, 0];
  const shift = { G: 0, F: -2, C: -1 }[clef];
  return steps.slice(0, Math.abs(key)).map((s) => ({ kind: key < 0 ? 'flat' : 'sharp', step: s + shift }));
}

/** Onsets per measure in chronological order, the input for align.py. */
export function toOnsets(score) {
  const systems = score.systems.map((s) => ({ top: s.top, bottom: s.bottom, bars: s.bars, measures: [] }));
  for (const [i, m] of score.measures.entries()) {
    const next = score.measures[i + 1];
    const at = new Map();
    for (const v of m.voices) {
      let t = 0;
      for (const n of v.notes) {
        if (n.space) {
          t += n.duration;
          continue;
        }
        if (!at.has(t)) at.set(t, []);
        const level = (p) => 'CDEFGAB'.indexOf(p.step) + 7 * p.octave;
        const levels = n.pitches.map(level);
        at.get(t).push({
          staff: v.staff,
          voice: v.voice,
          secondary: v.voice % 4 !== 1,
          cue: n.cue,
          slurs: n.slurs,
          dynamic: n.directions.find((d) => !'<>|'.includes(d)),
          value: Number(Object.keys(TYPES).find((k) => TYPES[k] === n.type)),
          dots: n.dots,
          triplet: n.triplet,
          kind: n.type === 'whole' ? 'whole' : n.type === 'half' ? 'hollow' : 'filled',
          pitches: n.pitches.map((p) => ({
            step: p.step,
            octave: p.octave,
            name: p.step + ({ '-1': '♭', 1: '♯' }[p.alter] ?? (p.natural ? '♮' : '')) + p.octave,
            tie: Boolean(p.tie),
            tieStop: Boolean(p.tieStop),
            displaced: levels.includes(level(p) - 1),
            accidental: printedAccidental(score, p),
          })),
        });
        t += n.duration;
      }
    }
    const onsets = [...at.entries()].sort((a, b) => a[0] - b[0]).map(([t, items]) => ({ t, items }));
    systems[m.system].measures.push({
      name: m.name, rests: m.rests,
      bar: ['repeat-end', 'double', 'final', 'open'].find((f) => m.flags.includes(f)) ?? (next?.flags.includes('repeat-start') ? 'repeat-start' : 'single'),
      // A repeat sign after the clef
      start: i === 0 && m.flags.includes('repeat-start'),
      onsets,
    });
  }
  const signature = { clefs: score.clefs, fifths: score.key, beats: score.beats, beat_type: score.beatType };
  return { signature, clefs: score.clefs, key: score.clefs.map((c) => keySigns(score.key, c)), keyOnce: Boolean(score.keyOnce), systems };
}

// Übersetzt das Ground-Truth-Textformat (siehe testdata/README.md) in MusicXML und prüft es dabei.

const TYPES = { 1: 'whole', 2: 'half', 4: 'quarter', 8: 'eighth', 16: '16th', 32: '32nd' };
const DIVISIONS = 8; // je Viertel
const SHARPS = ['F', 'C', 'G', 'D', 'A', 'E', 'B'];

const NOTE = /^(r|[a-g](?:bb|b|##|#|n)?\d~?(?:\+[a-g](?:bb|b|##|#|n)?\d~?)*)\/(\d+)(\.*)(.*)$/;

function parseNote(token) {
  const m = NOTE.exec(token);
  if (!m || !TYPES[m[2]]) throw new Error(`Unlesbare Note: ${token}`);
  const [, head, den, dots, tail] = m;
  let duration = (4 * DIVISIONS) / Number(den);
  duration = duration * 2 - duration / 2 ** dots.length;
  const note = {
    token, type: TYPES[den], dots: dots.length, duration,
    pitches: [], slurs: [], directions: [], beam: null, stem: null, fermata: false, cue: false, right: false,
  };
  if (head !== 'r') {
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
  const rest = tail.replace(/@(ppp|pp|p|mp|mf|fff|ff|f|sfz|sf)|([()])(\d)|([ud~^[\]<>|*&])/g, (_, dyn, paren, label, flag) => {
    if (dyn) note.directions.push(dyn);
    else if (paren) note.slurs.push({ start: paren === '(', label });
    else if (flag === 'u' || flag === 'd') note.stem = flag === 'u' ? 'up' : 'down';
    else if (flag === '~') note.pitches.forEach((p) => (p.tie = true));
    else if (flag === '^') note.fermata = true;
    else if (flag === '*') note.cue = true;
    else if (flag === '&') note.right = true;
    else if (flag === '[' || flag === ']') note.beam = flag;
    else note.directions.push(flag);
    return '';
  });
  if (rest) throw new Error(`Unbekannte Angabe "${rest}" in ${token}`);
  return note;
}

export function parseTruth(text) {
  const score = { title: '', key: 0, beats: 4, beatType: 4, clefs: ['G'], systems: [], measures: [], lyrics: [] };
  let measure = null;
  let lyrics = null;
  for (const raw of text.split('\n')) {
    const line = raw.replace(/^\s*#.*$/, '').trim();
    if (!line) continue;
    let m;
    if (lyrics && (m = /^(\d+)\.\s+(.*)$/.exec(line))) {
      lyrics.verses.push({ number: m[1], bars: m[2].split('|').map((b) => b.trim().split(/\s+/).filter(Boolean)) });
    } else if ((m = /^(title|key|time|clefs):\s*(.*)$/.exec(line))) {
      const v = m[2];
      if (m[1] === 'title') score.title = v;
      if (m[1] === 'key') score.key = Number(v);
      if (m[1] === 'clefs') score.clefs = v.split(/\s+/);
      if (m[1] === 'time') {
        const [frac, symbol] = v.split(/\s+/);
        [score.beats, score.beatType] = frac.split('/').map(Number);
        score.timeSymbol = symbol;
      }
    } else if ((m = /^system\s+(\d+)\s+(\d+)$/.exec(line))) {
      score.systems.push({ top: Number(m[1]), bottom: Number(m[2]), firstMeasure: score.measures.length });
    } else if ((m = /^measure\s+(\S+)(.*)$/.exec(line))) {
      const flags = m[2].trim().split(/\s+/).filter(Boolean);
      measure = { name: m[1], flags, voices: [], system: score.systems.length - 1 };
      score.measures.push(measure);
    } else if ((m = /^([RL])(\d):\s*(.*)$/.exec(line)) && measure) {
      const staff = m[1] === 'R' ? 1 : 2;
      measure.voices.push({ staff, voice: (staff - 1) * 4 + Number(m[2]), notes: m[3].split(/\s+/).map(parseNote) });
    } else if ((m = /^lyrics\s+(\S+)$/.exec(line))) {
      lyrics = { from: m[1], verses: [] };
      score.lyrics.push(lyrics);
    } else {
      throw new Error(`Unlesbare Zeile: ${line}`);
    }
  }
  resolveTies(score);
  attachLyrics(score);
  return score;
}

/** Trägt das Ende jedes Haltebogens ein; die Folgenote derselben Stimme muss dieselbe Tonhöhe haben. */
function resolveTies(score) {
  const pending = new Map();
  for (const measure of score.measures) {
    for (const v of measure.voices) {
      for (const note of v.notes) {
        const open = pending.get(v.voice) ?? [];
        for (const p of open) {
          const same = note.pitches.find((q) => q.step === p.step && q.octave === p.octave && q.alter === p.alter);
          if (!same) throw new Error(`Takt ${measure.name}: Haltebogen auf ${p.step}${p.octave} ohne Zielnote`);
          same.tieStop = true;
        }
        pending.set(v.voice, note.pitches.filter((p) => p.tie));
      }
    }
  }
}

/** Silben stehen auf den angeschlagenen Noten der ersten Stimme. */
function attachLyrics(score) {
  for (const block of score.lyrics) {
    const start = score.measures.findIndex((m) => m.name === block.from);
    if (start < 0) throw new Error(`Liedtext: Takt ${block.from} fehlt`);
    for (const verse of block.verses) {
      let inWord = false;
      verse.bars.forEach((syllables, i) => {
        const measure = score.measures[start + i];
        const notes = measure.voices
          .find((v) => v.voice === 1)
          .notes.filter((n) => n.pitches.length && !n.pitches.some((p) => p.tieStop));
        if (notes.length !== syllables.length) {
          throw new Error(`Takt ${measure.name}, Strophe ${verse.number}: ${syllables.length} Silben auf ${notes.length} Noten`);
        }
        syllables.forEach((s, k) => {
          const more = s.endsWith('-');
          const syllabic = inWord ? (more ? 'middle' : 'end') : more ? 'begin' : 'single';
          inWord = more;
          (notes[k].lyrics ??= []).push({ number: verse.number, syllabic, text: s.replace(/-$/, '') });
        });
      });
    }
  }
}

/** Prüft Taktsummen, Bögen und Gabeln; liefert Klartext-Meldungen. */
export function validate(score) {
  const problems = [];
  const full = (score.beats * 4 * DIVISIONS) / score.beatType;
  const slurs = new Set();
  let wedge = false;
  for (const m of score.measures) {
    const sums = m.voices.map((v) => v.notes.reduce((s, n) => s + n.duration, 0));
    // Nebenstimmen dürfen früher aufhören (im Druck oft ohne Pause), aber nie länger sein.
    if (sums.some((s, i) => s !== sums[0] && (m.voices[i].voice % 4 === 1 || s > sums[0]))) problems.push(`Takt ${m.name}: Stimmen unterschiedlich lang (${sums.map((s) => s / DIVISIONS)} Viertel)`);
    if (m.flags.includes('partial') ? sums[0] >= full : sums[0] !== full) {
      problems.push(`Takt ${m.name}: ${sums[0] / DIVISIONS} statt ${full / DIVISIONS} Viertel`);
    }
    for (const n of m.voices.flatMap((v) => v.notes.map((n) => ({ n, staff: v.staff })))) {
      for (const s of n.n.slurs.filter((s) => !s.start)) {
        if (!slurs.delete(`${n.staff}/${s.label}`)) problems.push(`Takt ${m.name}: Bogen ${s.label} endet ohne Anfang`);
      }
      for (const s of n.n.slurs.filter((s) => s.start)) {
        if (slurs.has(`${n.staff}/${s.label}`)) problems.push(`Takt ${m.name}: Bogen ${s.label} doppelt begonnen`);
        slurs.add(`${n.staff}/${s.label}`);
      }
    }
    for (const d of m.voices.flatMap((v) => v.notes.flatMap((n) => n.directions))) {
      if ('<>'.includes(d)) {
        if (wedge) problems.push(`Takt ${m.name}: Gabel beginnt, bevor die vorige endet`);
        wedge = true;
      }
      if (d === '|') {
        if (!wedge) problems.push(`Takt ${m.name}: Gabelende ohne Anfang`);
        wedge = false;
      }
    }
  }
  if (slurs.size) problems.push(`Offene Bögen: ${[...slurs]}`);
  if (wedge) problems.push('Offene Gabel am Ende');
  return problems;
}

/** Stabile Kennung, unter der eine Note auch im Neusatz wiederzufinden ist. */
export const noteId = (measure, voice, note, pitch) => `m${measure.name}-v${voice.voice}-n${note}-${pitch}`;

const esc = (s) => s.replaceAll('&', '&amp;').replaceAll('<', '&lt;');

function directionXml(d, staff) {
  const wedge = { '<': 'crescendo', '>': 'diminuendo', '|': 'stop' }[d];
  const body = wedge ? `<wedge type="${wedge}"/>` : `<dynamics><${d}/></dynamics>`;
  return `<direction placement="${staff === 1 ? 'above' : 'below'}"><direction-type>${body}</direction-type><staff>${staff}</staff></direction>`;
}

/** systemBreak: 'system' für die Ground Truth, 'page' für eine Seite je System (Prüfansicht). */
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
    const twoVoices = (staff) => m.voices.filter((v) => v.staff === staff).length > 1;
    m.voices.forEach((v, vi) => {
      if (vi > 0) xml += `<backup><duration>${m.voices[vi - 1].notes.reduce((s, n) => s + n.duration, 0)}</duration></backup>\n`;
      let beamed = false;
      v.notes.forEach((n, ni) => {
        xml += n.directions.filter((d) => d !== '|').map((d) => directionXml(d, v.staff)).join('');
        const beam = n.beam === '[' ? 'begin' : n.beam === ']' ? 'end' : beamed ? 'continue' : null;
        beamed = n.beam === '[' || (beamed && n.beam !== ']');
        const tail = `<duration>${n.duration}</duration>`;
        const common = `<voice>${v.voice}</voice><type${n.cue ? ' size="cue"' : ''}>${n.type}</type>${'<dot/>'.repeat(n.dots)}`;
        if (!n.pitches.length) {
          xml += `<note><rest/>${tail}${common}<staff>${v.staff}</staff></note>\n`;
        }
        n.pitches.forEach((p, i) => {
          const accidental =
            p.natural ? 'natural' : p.alter !== keyAlter(p.step) ? { '-1': 'flat', 1: 'sharp', 2: 'double-sharp', '-2': 'flat-flat' }[p.alter] : null;
          if (!p.natural && p.alter === 0 && keyAlter(p.step) !== 0) {
            throw new Error(`Takt ${m.name}: ${p.step}${p.octave} widerspricht der Tonart, bitte ${p.step.toLowerCase()}n oder Vorzeichen angeben`);
          }
          let notations = '';
          if (p.tieStop) notations += '<tied type="stop"/>';
          if (p.tie) notations += '<tied type="start"/>';
          if (i === 0) {
            for (const s of [...n.slurs].sort((a, b) => a.start - b.start)) {
              const place = Number(s.label) % 2 ? 'above' : 'below';
              notations += `<slur type="${s.start ? 'start' : 'stop'}" number="${(v.staff - 1) * 4 + Number(s.label)}"${s.start ? ` placement="${place}"` : ''}/>`;
            }
            if (n.fermata) notations += '<fermata type="upright"/>';
          }
          xml += `<note id="${noteId(m, v, ni, i)}"${n.right ? ' relative-x="15"' : ''}>${i ? '<chord/>' : ''}<pitch><step>${p.step}</step>${p.alter ? `<alter>${p.alter}</alter>` : ''}<octave>${p.octave}</octave></pitch>${tail}`;
          xml += (p.tieStop ? '<tie type="stop"/>' : '') + (p.tie ? '<tie type="start"/>' : '') + common;
          if (accidental) xml += `<accidental>${accidental}</accidental>`;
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

/** Einsätze je Takt in zeitlicher Reihenfolge, als Eingabe für align.py. */
export function toOnsets(score) {
  const systems = score.systems.map(() => ({ measures: [] }));
  for (const m of score.measures) {
    const at = new Map();
    for (const v of m.voices) {
      let t = 0;
      for (const n of v.notes) {
        if (!at.has(t)) at.set(t, []);
        const level = (p) => 'CDEFGAB'.indexOf(p.step) + 7 * p.octave;
        const levels = n.pitches.map(level);
        at.get(t).push({
          staff: v.staff,
          voice: v.voice,
          secondary: v.voice % 4 !== 1,
          cue: n.cue,
          kind: n.type === 'whole' ? 'whole' : n.type === 'half' ? 'hollow' : 'filled',
          pitches: n.pitches.map((p) => ({
            step: p.step,
            octave: p.octave,
            name: p.step + ({ '-1': '♭', 1: '♯' }[p.alter] ?? (p.natural ? '♮' : '')) + p.octave,
            displaced: levels.includes(level(p) - 1),
          })),
        });
        t += n.duration;
      }
    }
    const onsets = [...at.entries()].sort((a, b) => a[0] - b[0]).map(([t, items]) => ({ t, items }));
    systems[m.system].measures.push({ name: m.name, onsets });
  }
  return { clefs: score.clefs, systems };
}

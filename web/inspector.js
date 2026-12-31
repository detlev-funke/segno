// Panel with everything that can be changed about the selected symbol.

import { centerY } from './geometry.js';
import { BREATH, PEDALS } from './notation.js';

const VALUES = { 1: 'Whole', 2: 'Half', 4: 'Quarter', 8: 'Eighth', 16: 'Sixteenth', 32: 'Thirty-second', 64: 'Sixty-fourth' };
const SIGNS = [
  ['', '–', 'No accidental'],
  ['flat', '♭', 'Flat'],
  ['natural', '♮', 'Natural'],
  ['sharp', '♯', 'Sharp'],
  ['double-sharp', 'x', 'Double sharp'],
  ['double-flat', '♭♭', 'Double flat'],
];
const BARS = ['single', 'double', 'final', 'repeat start', 'repeat end', 'repeat end and start'];
const MARKS = ['pppp', 'ppp', 'pp', 'p', 'mp', 'mf', 'f', 'ff', 'fff', 'ffff', 'sf', 'sfz', 'sffz', 'fz', 'fp', BREATH, ...Object.keys(PEDALS)];
const MARK_NAMES = { [BREATH]: 'Breath mark', 'Ped.': 'Pedal', '*': 'Pedal up' };
export const ARTICULATIONS = { staccato: 'Staccato', tenuto: 'Tenuto', accent: 'Accent', marcato: 'Marcato', fermata: 'Fermata', arpeggio: 'Arpeggio', trill: 'Trill', tremolo: 'Tremolo', bracket: 'Bracket' };
const CLEFS = { G2: 'Treble', 'G2-1': 'Octave-lower treble', F4: 'Bass', C3: 'Alto', C4: 'Tenor', C1: 'Soprano', C2: 'Mezzo-soprano', F3: 'Baritone', G1: 'French violin', P3: 'Percussion' };
const JUMPS = { segno: 'Segno (sign)', coda: 'Coda (sign)', 'To Coda': 'To Coda', Fine: 'Fine', 'D.C.': 'D.C.', 'D.C. al Fine': 'D.C. al Fine', 'D.C. al Coda': 'D.C. al Coda', 'D.S.': 'D.S.', 'D.S. al Fine': 'D.S. al Fine', 'D.S. al Coda': 'D.S. al Coda' };
const METERS = ['C', 'C|', '2/2', '3/2', '4/2', '2/4', '3/4', '4/4', '5/4', '6/4', '7/4', '3/8', '6/8', '7/8', '9/8', '12/8'];
const METER_NAMES = { C: 'C (common time)', 'C|': 'C with a stroke (cut time)' };

const TEXTS = { title: 'Title', subtitle: 'Subtitle', composer: 'Composer', lyricist: 'Words by', arranger: 'Arranger', rights: 'Copyright', verse: 'Verse', name: 'Voice or instrument', other: 'Other text' };

const plural = (n, word) => `${n} ${word}${n === 1 ? '' : 's'}`;
export const keyName = (key) => (key === 0 ? 'No sharps or flats' : plural(Math.abs(key), key > 0 ? 'sharp' : 'flat'));
const KEYS = Array.from({ length: 15 }, (_, i) => [7 - i, keyName(7 - i)]);
/** Duration in quarters, given in 768ths of a whole note. */
const beats = (n) => plural(+(n / 192).toFixed(2), 'quarter');

const make = (tag, props = {}, ...children) => {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...children);
  return e;
};
const heading = (title, text) => make('p', { className: 'what' }, make('strong', { textContent: title }), text ?? '');
const button = (text, onclick, className = '') => make('button', { type: 'button', textContent: text, className, onclick });
const row = (...buttons) => make('div', { className: 'row' }, ...buttons);

/** One choice out of a few, as a row of buttons: [value, text, spoken name]. */
function choice(name, options, current, change) {
  const group = make('div', { className: 'choice' });
  group.setAttribute('role', 'group');
  group.setAttribute('aria-label', name);
  for (const [value, text, spoken] of options) {
    const b = button(text, () => value !== current && change(value));
    b.setAttribute('aria-pressed', value === current);
    if (spoken) b.setAttribute('aria-label', spoken);
    if (spoken) b.title = spoken;
    group.append(b);
  }
  return make('div', { className: 'field' }, make('span', { textContent: name }), group);
}

function select(name, options, current, change) {
  const s = make('select', { onchange: () => change(s.value) });
  s.append(...options.map(([value, text]) => new Option(text, value, false, String(value) === String(current))));
  return make('label', { className: 'field' }, make('span', { textContent: name }), s);
}

function input(name, value, change) {
  const i = make('input', { type: 'text', value, onchange: () => change(i.value.trim()) });
  return make('label', { className: 'field' }, make('span', { textContent: name }), i);
}

const value = (item, change) => {
  const values = [1, 2, 4, 8, 16, 32, 64].map((v) => [v, String(v), VALUES[v]]);
  return choice('Value', values, item.value, (v) => change({ value: v }));
};
const dots = (item, change) => {
  const options = [
    [0, '–', 'No dot'],
    [1, '.', 'Dotted'],
    [2, '..', 'Double dotted'],
    [3, '...', 'Triple dotted'],
  ];
  return choice('Dots', options, item.dots, (v) => change({ dots: v }));
};
const triplet = (item, change) => {
  const options = [
    [false, 'No'],
    [true, 'Three in the time of two'],
  ];
  return choice('Triplet', options, item.triplet, (v) => change({ triplet: v }));
};
/**
 * Text field of a syllable, a chord symbol or other words. Enter saves it and goes on to the next one. `shown` is the text that was not typed by the
 * user, `save(text, next)` stores the current one.
 */
function textField(text, save, name = 'Text') {
  const field = make('input', { type: 'text', id: 'syllable', value: text, autocomplete: 'off', spellcheck: false, enterKeyHint: 'next' });
  field.setAttribute('autocapitalize', 'off');
  Object.assign(field, { shown: text, save });
  field.addEventListener('change', () => field.value !== field.shown && field.save(field.value, false));
  field.addEventListener('keydown', (e) => {
    if (e.isComposing || (e.key !== 'Enter' && e.key !== 'Escape')) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === 'Enter') field.save(field.value, true);
    else {
      field.value = field.shown;
      field.blur();
    }
  });
  return make('label', { className: 'field' }, make('span', { textContent: name }), field);
}
/** The text of a syllable with the number of the verse in front of it */
const numbered = ({ number, text }) => (number ? `${number.text} ${text}` : text);
/** Verses from 1 to the one after the last. */
const verses = (page, own) => {
  const count = Math.min(10, Math.max(own + 1, ...page.lyrics.map((l) => l.verse + 2)));
  return Array.from({ length: count }, (_, i) => [i, `Verse ${i + 1}`]);
};

const timed = (item, what) => `${VALUES[item.value]}${['', ', dotted', ', double dotted', ', triple dotted'][item.dots]}${item.triplet ? ' triplet' : ''} ${what}`;
const place = (item) => {
  const measure = item.measure === undefined ? '' : `, measure ${item.measure + 1} of the line`;
  const sure = item.manual ? ', set by hand' : item.sure === undefined ? '' : `, confidence ${item.sure} %`;
  return `Staff ${item.staff + 1}${measure}${sure}`;
};

/** `act`: what the editor can do, see app.js. */
export function inspector(page, selection, act) {
  const item = page[selection.layer][selection.index];
  const { change, remove } = act;
  const save = (text, next) => act.syllable(text, next, selection);
  const own = selection.layer === 'notes' && page.lyrics.find((l) => page.notes[l.note]?.chord === item.chord);
  const clapped = page.staves[item.staff]?.single;
  const forms = {
    notes: () => [
      heading(`${timed(item, 'note')} ${item.name}`, place(item)),
      !clapped && row(button('Higher', () => change({ step: item.step + 1 })), button('Lower', () => change({ step: item.step - 1 }))),
      !clapped && choice('Accidental', SIGNS, item.accidental ?? '', act.accidental),
      value(item, change),
      dots(item, change),
      item.value > 1 &&
        choice(
          'Stem',
          [
            ['up', 'Up'],
            ['down', 'Down'],
          ],
          item.stem,
          (stem) => change({ stem }),
        ),
      item.value > 4 &&
        choice(
          'Beam to the next note',
          [
            [false, 'No'],
            [true, 'Yes'],
          ],
          item.beam,
          (beam) => change({ beam }),
        ),
      triplet(item, change),
      choice(
        'Size',
        [
          ['normal', 'Normal'],
          ['cue', 'Small print'],
          ['plain', 'Grace note'],
          ['slash', 'Grace note with a slash'],
        ],
        item.grace ?? (item.cue ? 'cue' : 'normal'),
        (size) => change({ cue: size !== 'normal', grace: size === 'plain' || size === 'slash' ? size : null }),
      ),
      row(button('Add to chord', act.chord), button('Insert note after', () => act.insert('notes')), button('Insert rest after', () => act.insert('rests'))),
      row(button('Tie or slur to the next note', act.link), button(own ? `Lyrics: ${own.text}` : 'Add lyrics', () => act.sing(selection.index, own?.verse))),
      row(button('Delete note', remove, 'delete')),
    ],
    rests: () => [
      heading(timed(item, 'rest'), place(item)),
      value(item, change),
      dots(item, change),
      triplet(item, change),
      row(button('Higher', () => change({ step: item.step + 2 })), button('Lower', () => change({ step: item.step - 2 }))),
      row(button('Insert note after', () => act.insert('notes')), button('Insert rest after', () => act.insert('rests'))),
      row(button('Delete rest', remove, 'delete')),
    ],
    accidentals: () => [
      heading('Accidental', `${place(item)}. For the note to its right or the key signature`),
      choice('Kind', SIGNS.slice(1), item.kind, (kind) => change({ kind })),
      row(button('Higher', () => change({ step: item.step + 1 })), button('Lower', () => change({ step: item.step - 1 }))),
      row(button('Delete accidental', remove, 'delete')),
    ],
    dynamics: () => [
      heading(MARK_NAMES[item.mark] ?? 'Dynamics', place(item)),
      select('Mark', (MARKS.includes(item.mark) ? MARKS : [item.mark, ...MARKS]).map((m) => [m, MARK_NAMES[m] ?? m]), item.mark, (mark) => change({ mark })),
      row(button('Delete mark', remove, 'delete')),
    ],
    directions: () => {
      const saveText = (text) => text.trim() && text !== item.text && change({ text });
      return [
        item.framed
          ? heading('Rehearsal mark', `${place(item)}. It belongs to the beginning of the measure.`)
          : heading('Tempo or expression', `${place(item)}. It applies from the note below or above its beginning.`),
        textField(item.text, saveText, item.framed ? 'Number or letter' : 'Words, such as rit. or dolce'),
        choice(
          'Kind',
          [
            [false, 'Words'],
            [true, 'In a frame', 'Rehearsal mark in a frame'],
          ],
          item.framed,
          (framed) => change({ framed }),
        ),
        row(button(item.framed ? 'Delete mark' : 'Delete words', remove, 'delete')),
      ];
    },
    texts: () => {
      const about = item.kind === 'verse' && item.verse ? `Verse ${item.verse}` : TEXTS[item.kind];
      return [
        heading(about, item.manual ? 'Set by hand.' : `${item.sure} % sure.`),
        textField(item.text, (text) => text.trim() && text !== item.text && change({ text }), 'This line of text'),
        select('Kind', Object.entries(TEXTS), item.kind, (kind) => change({ kind, verse: kind === 'verse' ? (item.verse ?? 2) : null })),
        ...(item.kind === 'verse' ? [input('Number of the verse', item.verse ?? '', (n) => change({ verse: Math.round(Number(n)) > 0 ? Math.round(Number(n)) : null }))] : []),
        row(button('Delete line', remove, 'delete')),
      ];
    },
    articulations: () => {
      const note = page.notes[item.note];
      const side = ['arpeggio', 'bracket'].includes(item.kind) ? 'in front of' : item.kind === 'tremolo' ? (page.notes[item.to] ? 'from' : 'at') : item.above ? 'above' : 'below';
      const at = note ? ` ${side} ${note.name}` : ' at a rest';
      return [
        heading(`${ARTICULATIONS[item.kind]}${at}`, `${place(item)}. Drag it to another note to move it.`),
        select('Kind', Object.entries(ARTICULATIONS), item.kind, (kind) => change({ kind })),
        row(button(`Delete ${item.kind}`, remove, 'delete')),
      ];
    },
    fingerings: () => [
      heading(`Finger ${item.digit} for ${page.notes[item.note]?.name ?? 'a note'}`, `${place(item)}. Drag it to another note to move it.`),
      choice('Finger', [1, 2, 3, 4, 5].map((d) => [d, String(d)]), item.digit, (digit) => change({ digit })),
      row(button('Delete finger', remove, 'delete')),
    ],
    hairpins: () => [
      heading(item.opens ? 'Crescendo' : 'Diminuendo', `${place(item)}. Drag an end on the page to move it.`),
      choice(
        'Kind',
        [
          [true, '<', 'Crescendo'],
          [false, '>', 'Diminuendo'],
        ],
        item.opens,
        (opens) => change({ opens }),
      ),
      row(button(`Delete ${item.opens ? 'crescendo' : 'diminuendo'}`, remove, 'delete')),
    ],
    octaves: () => [
      heading(item.above ? 'One octave higher' : 'One octave lower', `${place(item)}. Drag an end on the page to move it.`),
      choice(
        'Notes sound',
        [
          [true, '8va', 'One octave higher, line above the staff'],
          [false, '8vb', 'One octave lower, line below the staff'],
        ],
        item.above,
        (above) => {
          // To the other side of the staff
          const other = ([x, y]) => [x, 2 * centerY(page.staves[item.staff], x) - y];
          const y = other([item.x, item.y])[1];
          change({ above, from: other(item.from), to: other(item.to), y });
        },
      ),
      row(button('Delete octave line', remove, 'delete')),
    ],
    pedallines: () => {
      const all = [item.from[0], ...item.changes, item.to[0]];
      const gaps = all.slice(1).map((x, i) => [x - all[i], (x + all[i]) / 2]);
      const widest = gaps.reduce((a, b) => (b[0] > a[0] ? b : a));
      const note = 'Drag an end or a tip on the page to move it. A tip that is dropped at an end or at another tip goes away.';
      return [
        heading('Pedal bracket', `${place(item)}. ${note}`),
        choice('Begins', [[true, 'Pressed here'], [false, 'From the line before']], item.opens, (opens) => change({ opens })),
        choice('Ends', [[true, 'Released here'], [false, 'Goes on in the next line']], item.closes, (closes) => change({ closes })),
        widest[0] > 3 * item.s && row(button('Add a change of the pedal', () => change({ changes: [...item.changes, widest[1]].sort((a, b) => a - b) }))),
        row(button('Delete pedal bracket', remove, 'delete')),
      ];
    },
    trilllines: () => [
      heading('Wavy line of a trill', `${place(item)}. Drag an end on the page to move it.`),
      choice('Begins', [[true, 'Here'], [false, 'In the line before']], item.opens, (opens) => change({ opens })),
      choice('Ends', [[true, 'Here'], [false, 'In the next line']], item.closes, (closes) => change({ closes })),
      row(button('Delete wavy line', remove, 'delete')),
    ],
    endings: () => {
      const numbers = (text) => (text.match(/\d+/g) ?? []).map(Number);
      const lefts = [
        [true, 'Begins here'],
        [false, 'Goes on from the line before'],
      ];
      const rights = [
        [true, 'Has a hook'],
        [false, 'Is open'],
      ];
      return [
        heading('Ending', `${place(item)}. It is only played in these repetitions. Drag an end on the page to move it.`),
        input('Numbers, such as 1, 2', item.numbers.join(', '), (text) => numbers(text).length && change({ numbers: numbers(text) })),
        choice('Left end', lefts, item.begins, (begins) => change({ begins })),
        choice('Right end', rights, item.closed, (closed) => change({ closed })),
        row(button('Delete ending', remove, 'delete')),
      ];
    },
    jumps: () => [
      heading(JUMPS[item.kind], place(item)),
      select('Sign or words', Object.entries(JUMPS), item.kind, (kind) => change({ kind })),
      row(button('Delete sign', remove, 'delete')),
    ],
    keychanges: () => [
      heading('Key change', `${place(item)}${item.announced ? '. It announces the key of the next line.' : '. For all staves that are played together.'}`),
      select('Key signature', KEYS, item.key, (key) => change({ key: Number(key) })),
      row(button('Delete key change', remove, 'delete')),
    ],
    lyrics: () => {
      const note = page.notes[item.note];
      const where = `Staff ${item.staff + 1}${note ? `, sung to ${note.name}` : ', without a note'}`;
      const sure = item.manual ? ', set by hand' : `, confidence ${item.sure} %`;
      const left = note ? 'Too doubtful for the score. Correct or confirm it.' : 'It is not in the score. Drag it to its note.';
      const ends = [
        [false, 'Ends here'],
        [true, 'Goes on (hyphen)'],
      ];
      const lines = [
        [false, 'No line'],
        [true, 'Line until its last note'],
      ];
      return [
        heading('Syllable', `${where}${sure}.${item.written ? '' : ` ${left}`}`),
        textField(numbered(item), save, 'Text, also with the number of the verse'),
        row(button('Previous syllable', () => act.step(-1)), button('Next syllable', () => act.step(1))),
        !item.manual && item.sure <= 50 && row(button('This is right', () => save(numbered(item), true), 'main')),
        choice('Word', ends, item.hyphen, (hyphen) => change({ hyphen })),
        !item.hyphen && choice('Held', lines, Boolean(item.line), (held) => change({ held })),
        select('Verse', verses(page, item.verse), item.verse, (verse) => change({ verse: Number(verse) })),
        row(button('To the note before', () => act.sway(-1)), button('To the note after', () => act.sway(1))),
        row(button('Delete syllable', remove, 'delete')),
      ];
    },
    chords: () => {
      const saveText = (text, next) => act.chordText(text, next, selection);
      const sure = item.manual ? 'set by hand' : `confidence ${item.sure} %`;
      const other = 'This is not a chord symbol, such as Am7, B♭, F#sus4 or D/F#. In the score, it is written as plain text.';
      return [
        heading('Chord symbol', `Staff ${item.staff + 1}, measure ${item.measure + 1} of the line, ${sure}.`),
        textField(item.text, saveText, 'Name'),
        !item.known && make('p', { className: 'warning', textContent: other }),
        row(button('Previous chord symbol', () => act.step(-1)), button('Next chord symbol', () => act.step(1))),
        !item.manual && item.sure <= 50 && row(button('This is right', () => saveText(item.text, true), 'main')),
        row(button('Delete chord symbol', remove, 'delete')),
      ];
    },
    /** A new syllable below the selected note. */
    singing: () => [
      heading(`New syllable below ${item.name}`, 'Enter goes on to the next note. A hyphen at the end joins the syllable to the next one.'),
      textField('', save),
      select('Verse', verses(page, selection.syllable), selection.syllable, (verse) => act.sing(selection.index, Number(verse))),
      row(button('Previous note', () => act.step(-1)), button('Next note', () => act.step(1))),
    ],
    barlines: () => [
      heading('Barline', `${place(item)}. Changes apply to all staves that are played together.`),
      select('Kind', BARS.map((b) => [b, b[0].toUpperCase() + b.slice(1)]), item.kind, (kind) => change({ kind })),
      row(button('Delete barline', remove, 'delete')),
    ],
    changes: () => [
      heading('Clef change', `${place(item)}. For the notes to its right`),
      select('Clef', Object.entries(CLEFS).map(([v, name]) => [v, `${name} clef`]), item.clef, (clef) => change({ clef })),
      row(button('Delete clef change', remove, 'delete')),
    ],
    curves: () => {
      const [from, to] = [page.notes[item.from], page.notes[item.to]];
      const sides = [
        [true, 'Above'],
        [false, 'Below'],
      ];
      const kinds = [
        [true, 'Tie'],
        [false, 'Slur'],
      ];
      return [
        heading(`${item.tie ? 'Tie' : 'Slur'} from ${from.name} to ${to.name}`, `${place(item)}. Drag an end to another note to move it.`),
        from.pitch === to.pitch && from.alter === to.alter && choice('Kind', kinds, item.tie, (tie) => change({ tie })),
        choice('Side', sides, item.above, (above) => change({ above })),
        choice('Line', [[false, 'Solid'], [true, 'Dashed']], item.dashed, (dashed) => change({ dashed })),
        row(button('Start earlier', () => act.shift('from', -1)), button('Start later', () => act.shift('from', 1))),
        row(button('End earlier', () => act.shift('to', -1)), button('End later', () => act.shift('to', 1))),
        row(button(`Delete ${item.tie ? 'tie' : 'slur'}`, remove, 'delete')),
      ];
    },
    staves: () => staff(page, selection, act),
  };
  return forms[selection.syllable === undefined ? selection.layer : 'singing']().filter(Boolean);
}

function staff(page, { index, measure }, act) {
  const item = page.staves[index];
  const problem = page.measures.find((m) => m.staff === index && m.measure === measure);
  const clefs = CLEFS[item.clef] ? CLEFS : { ...CLEFS, [item.clef]: item.clef };
  const joints = [
    ['separate', 'Not connected'],
    ['system', 'Played together, other instrument'],
    ['part', 'Same instrument, like a piano'],
  ];
  return [
    problem &&
      heading(
        `Measure ${measure + 1} does not add up`,
        `${beats(problem.sum)} instead of ${beats(page.length)}: a note or rest is missing, too much or has the wrong value.`,
      ),
    heading(`Staff ${index + 1}`, 'Drag its corners if the lines are not where they should be.'),
    choice(
      'Lines',
      [
        [false, 'Five'],
        [true, 'One, for clapping'],
      ],
      item.single,
      act.lines,
    ),
    select('Clef', Object.entries(clefs).map(([v, name]) => [v, `${name} clef`]), item.clef, (clef) => act.clef(clef, false)),
    select('Key signature', KEYS, item.key, (key) => act.key(Number(key), false)),
    page.staves.length > 1 && row(button('Use clef and key for all lines', () => act.everywhere(item.clef, item.key))),
    index + 1 < page.staves.length && select('Staff below', joints, item.joint, act.joint),
    row(button('Delete staff', act.remove, 'delete')),
  ];
}

/** Facts about the whole piece, shown while nothing is selected. */
export function piece(page, titles, act) {
  const meter = page.meter ?? '';
  const meters = METERS.includes(meter) || !meter ? METERS : [meter, ...METERS];
  // The printed names, unless others were typed. Two voices on one staff have a line each.
  const parts = Array.from({ length: page.parts }, (_, i) =>
    input(page.parts > 1 ? `Instrument ${i + 1}` : 'Instrument', (page.titles.parts[i] ?? '').replaceAll('\n', ' / '), (name) => {
      const names = Array.from({ length: page.parts }, (_, k) => titles.parts[k] ?? '');
      names[i] = name.replaceAll(' / ', '\n');
      act.titles({ parts: names });
    }),
  );
  return [
    heading('Correct the page', 'Select a symbol to change, move or delete it, or add one that is missing.'),
    // Names that were read from the page, unless others were typed
    input('Title', page.titles.title, (title) => act.titles({ title })),
    input('Composer', page.titles.composer, (composer) => act.titles({ composer })),
    input('Words by', page.titles.lyricist, (lyricist) => act.titles({ lyricist })),
    input('Arranger', page.titles.arranger, (arranger) => act.titles({ arranger })),
    ...parts,
    select('Time signature', [['', 'None'], ...meters.map((m) => [m, METER_NAMES[m] ?? m])], meter, act.meter),
  ];
}

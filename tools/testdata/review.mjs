// Prüfansicht für die Ground Truth: je Notenzeile oben das Foto mit Overlay, darunter der Neusatz.
import createVerovioModule from 'verovio/wasm';
import { VerovioToolkit } from 'verovio/esm';
import { noteId, toMusicXml } from './truth.mjs';

const DIVISIONS = 8;
const esc = (s) => String(s).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('"', '&quot;');

function jpegSize(buf) {
  for (let i = 2; i < buf.length; ) {
    const marker = buf[i + 1];
    if (marker >= 0xc0 && marker <= 0xc3) return { height: buf.readUInt16BE(i + 5), width: buf.readUInt16BE(i + 7) };
    i += 2 + buf.readUInt16BE(i + 2);
  }
  throw new Error('Kein JPEG');
}

/** Töne je System zum Abspielen: [Start, Dauer, MIDI] in Vierteln; gehaltene Noten klingen durch. */
function playback(score, si) {
  const events = [];
  let start = 0;
  const measures = [];
  for (const m of score.measures.filter((m) => m.system === si)) {
    measures.push({ name: m.name, start });
    for (const v of m.voices) {
      let t = start;
      for (const n of v.notes) {
        for (const p of n.pitches) {
          const midi = 12 * (p.octave + 1) + { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 }[p.step] + p.alter;
          const held = p.tieStop && events.find((e) => e.voice === v.voice && e.midi === midi && e.end === t);
          if (held) held.end += n.duration / DIVISIONS;
          else events.push({ voice: v.voice, start: t, end: t + n.duration / DIVISIONS, midi });
        }
        t += n.duration / DIVISIONS;
      }
    }
    start += m.voices[0].notes.reduce((s, n) => s + n.duration, 0) / DIVISIONS;
  }
  return { length: start, measures, notes: events.map((e) => [e.start, e.end - e.start, e.midi]) };
}

/**
 * Bei zwei Stimmen auf demselben Ton setzt Verovio die Note mit Hals nach unten immer links. Steht sie im
 * Druck rechts (Zeichen & in truth.txt), wird sie hier samt Hals, Balkenanfang, Hilfslinie und Bogen verschoben.
 */
function placeRight(svg, score, si) {
  const HEAD_TO_HEAD = 290; // in Verovio-Einheiten, 180 = ein Linienabstand
  const DOT_LIFT = 40;
  const replaceOnce = (pattern, fn) => {
    if (!pattern.test(svg)) throw new Error(`Neusatz: ${pattern} nicht gefunden`);
    svg = svg.replace(pattern, fn);
  };
  for (const m of score.measures.filter((m) => m.system === si)) {
    for (const v of m.voices) {
      v.notes.forEach((n, ni) => {
        if (!n.right) return;
        if (ni !== 0) throw new Error(`Takt ${m.name}: & wird bisher nur für die erste Note im Takt unterstützt`);
        const other = m.voices.find((o) => o.staff === v.staff && o !== v);
        const id = noteId(m, v, 0, 0);
        const otherId = noteId(m, other, 0, 0);
        const headX = (i) => Number(new RegExp(`id="${i}"[\\s\\S]*?translate\\((\\d+),`).exec(svg)[1]);
        const from = headX(id);
        const dx = headX(otherId) + HEAD_TO_HEAD - from;
        const shift = (x) => Number(x) + dx;
        // Kopf und Hals
        replaceOnce(new RegExp(`(id="${id}"[\\s\\S]*?translate\\()(\\d+)`), (_, a, x) => a + shift(x));
        replaceOnce(new RegExp(`(id="${id}"[\\s\\S]*?class="stem">\\s*<path d="M)(\\d+)( \\d+ L)(\\d+)`), (_, a, x, b, y) => a + shift(x) + b + shift(y));
        // Balkenanfang: die Eckpunkte auf Höhe des Halses
        if (n.beam === '[') {
          replaceOnce(new RegExp(`(<polygon points=")([^"]+)("[^>]*>\\s*<g id="${id}")`), (_, a, points, b) => {
            const left = Math.min(...points.split(' ').map((p) => Number(p.split(',')[0])));
            const moved = points.split(' ').map((p) => p.split(',').map(Number)).map(([x, y]) => [x === left ? shift(x) : x, y]);
            return a + moved.map((p) => p.join(',')).join(' ') + b;
          });
        }
        // Eigene Hilfslinie; Verovio lässt sie knapp links vom Kopf beginnen
        svg = svg.replace(/(class="ledgerLines[^"]*">)([\s\S]*?)(<\/g>)/g, (_, a, body, z) =>
          a + body.replace(/M(\d+) (\d+) L(\d+)/g, (all, x0, y, x1) =>
            Math.abs(Number(x0) - from) < 60 ? `M${shift(x0)} ${y} L${shift(x1)}` : all) + z);
        // Bogen: Anfang mitnehmen, Ende stehen lassen
        const slur = new RegExp(`(data-startid="#?${id}"[^>]*>\\s*<path d=")([^"]+)`);
        if (slur.test(svg)) {
          svg = svg.replace(slur, (_, a, d) => {
            const xs = [...d.matchAll(/(-?\d+)[ ,](-?\d+)/g)].map((p) => Number(p[1]));
            const [lo, hi] = [Math.min(...xs), Math.max(...xs)];
            return a + d.replace(/(-?\d+)([ ,])(-?\d+)/g, (_, x, sep, y) => Math.round(Number(x) + (dx * (hi - x)) / (hi - lo)) + sep + y);
          });
        }
        if (other.notes[0].dots) {
          replaceOnce(new RegExp(`(id="${otherId}"[\\s\\S]*?<ellipse cx="\\d+" cy=")(\\d+)`), (_, a, y) => a + (Number(y) - DOT_LIFT));
        }
      });
    }
  }
  return svg;
}

export async function reviewPage(score, { photo, staves, positions }) {
  const { width } = jpegSize(photo);
  const tk = new VerovioToolkit(await createVerovioModule());
  tk.setOptions({
    breaks: 'encoded', pageWidth: 2150, pageHeight: 2970, adjustPageHeight: true, svgViewBox: true, scale: 100,
    header: 'none', footer: 'none', mnumInterval: 1, minLastJustification: 0, staffLineWidth: 0.26, ledgerLineThickness: 0.35, xmlIdSeed: 1, svgAdditionalAttribute: ['slur@startid'],
    pageMarginLeft: 50, pageMarginRight: 50, pageMarginTop: 50, pageMarginBottom: 50,
  });
  if (!tk.loadData(toMusicXml(score, { systemBreak: 'page' }))) throw new Error('Verovio konnte die Ground Truth nicht laden');
  if (tk.getPageCount() !== score.systems.length) throw new Error(`Neusatz hat ${tk.getPageCount()} Seiten statt ${score.systems.length}`);

  const perSystem = score.clefs.length;
  const sections = score.systems.map((sys, si) => {
    const group = staves.slice(si * perSystem, (si + 1) * perSystem);
    const bars = positions.measures.filter((m) => m.system === si);
    const names = new Set(bars.map((b) => b.measure));
    const heads = positions.heads.filter((h) => names.has(h.measure));
    const [top, bottom] = [sys.top - 14, sys.bottom];
    const lines = group.flatMap((s) => s.lines).map((l) => `<polyline points="${l.map((p) => p.join(',')).join(' ')}"/>`);
    const strokes = [...bars.map((b) => b.x0), bars.at(-1).x1].map((x) => {
      const at = (line) => line.reduce((a, p) => (Math.abs(p[0] - x) < Math.abs(a[0] - x) ? p : a))[1];
      return `<line x1="${x}" x2="${x}" y1="${at(group[0].lines[0])}" y2="${at(group.at(-1).lines[4])}"/>`;
    });
    const marks = heads.map((h) => {
      const shape = `cx="${h.x}" cy="${h.y}" rx="${(h.s * 0.7).toFixed(1)}" ry="${(h.s * 0.5).toFixed(1)}" transform="rotate(-20 ${h.x} ${h.y})"`;
      return `<ellipse class="${h.kind}" data-m="${esc(h.measure)}" data-t="${h.t / DIVISIONS}" ${shape}><title>Takt ${esc(h.measure)}: ${h.name}</title></ellipse>`;
    });
    const labels = heads.map((h) => `<text x="${h.x + h.s * 0.85}" y="${h.y + 3}">${h.name}</text>`);
    const hits = bars.map(
      (b) =>
        `<g class="hit" data-m="${esc(b.measure)}" tabindex="0" role="button" aria-label="Takt ${esc(b.measure)} markieren">` +
        `<rect x="${b.x0}" y="${top}" width="${b.x1 - b.x0}" height="${bottom - top}"/>` +
        `<text x="${b.x0 + 3}" y="${top + 14}">${esc(b.measure)}</text></g>`,
    );
    return `<section>
<header><h2>Zeile ${si + 1}</h2><button class="play" data-system="${si}">▶ Abspielen</button></header>
<div class="scroll"><div class="pair">
<svg class="photo" viewBox="0 ${top} ${width} ${bottom - top}">
<image width="${width}" href=""/>
<g class="overlay"><g data-layer="lines">${lines.join('')}</g><g data-layer="bars">${strokes.join('')}</g>
<g data-layer="heads">${marks.join('')}</g><g data-layer="names">${labels.join('')}</g></g>
<g class="hits">${hits.join('')}</g>
</svg>
<div class="engraved">${placeRight(tk.renderToSVG(si + 1), score, si)}</div>
</div></div></section>`;
  });

  const data = {
    title: score.title,
    photo: `data:image/jpeg;base64,${photo.toString('base64')}`,
    systems: score.systems.map((_, si) => playback(score, si)),
  };
  return PAGE.replaceAll('%TITLE%', () => esc(score.title))
    .replace('%SECTIONS%', () => sections.join('\n'))
    .replace('%DATA%', () => JSON.stringify(data).replaceAll('<', '\\u003c'));
}

const PAGE = `<!DOCTYPE html>
<html lang="de">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Prüfung: %TITLE%</title>
<style>
:root { --bg: #f4f5f6; --card: #fff; --ink: #1c2126; --muted: #5b6670; --edge: #d5dade; --mark: #c2410c;
  --filled: #d6004a; --hollow: #0b5fe0; --whole: #8a2be2; --lines: #0a8f8f; --bars: #15803d; }
@media (prefers-color-scheme: dark) { :root { --bg: #15181b; --card: #1f2428; --ink: #e8ebee; --muted: #9aa5af; --edge: #363d44; --mark: #fb923c; } }
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: var(--ink); font: 16px/1.5 system-ui, sans-serif; }
main { max-width: 1400px; margin: 0 auto; padding: 20px 16px 48px; }
h1 { font-size: 1.5rem; margin: 0 0 4px; } h2 { font-size: 1.05rem; margin: 0; }
p { margin: 0 0 12px; max-width: 70ch; color: var(--muted); }
.bar { position: sticky; top: 0; z-index: 2; display: flex; flex-wrap: wrap; gap: 8px 18px; align-items: center;
  background: var(--card); border: 1px solid var(--edge); border-radius: 8px; padding: 10px 14px; margin-bottom: 16px; font-size: .92rem; }
.bar label { display: inline-flex; align-items: center; gap: 6px; }
.swatch { width: 12px; height: 12px; border-radius: 50%; display: inline-block; }
button { font: inherit; font-size: .92rem; min-height: 36px; padding: 4px 14px; border-radius: 6px; border: 1px solid var(--edge); background: var(--card); color: var(--ink); cursor: pointer; }
button:focus-visible, .hit:focus-visible rect { outline: 2px solid var(--hollow); }
section { background: var(--card); border: 1px solid var(--edge); border-radius: 8px; margin-bottom: 20px; overflow: hidden; }
section header { display: flex; justify-content: space-between; align-items: center; padding: 10px 14px; }
.scroll { overflow-x: auto; } .pair { min-width: 860px; }
svg.photo { display: block; width: 100%; }
.engraved { background: #fff; color: #000; border-top: 1px solid var(--edge); } .engraved svg { display: block; width: 100%; height: auto; }
.overlay { opacity: var(--opacity, .8); pointer-events: none; }
[data-layer=lines] { fill: none; stroke: var(--lines); stroke-width: 1.2; }
[data-layer=bars] { stroke: var(--bars); stroke-width: 3; }
[data-layer=heads] ellipse { fill-opacity: .45; stroke-width: 1.4; }
.filled { fill: var(--filled); stroke: var(--filled); } .hollow { fill: var(--hollow); stroke: var(--hollow); } .whole { fill: var(--whole); stroke: var(--whole); }
ellipse.now { fill: #ffb300; stroke: #ff6f00; fill-opacity: .9; }
[data-layer=names] text { font: 700 10px system-ui, sans-serif; fill: #111; stroke: #fff; stroke-width: 2.5; paint-order: stroke; }
.hit { cursor: pointer; } .hit rect { fill: transparent; }
.hit text { font: 700 15px system-ui, sans-serif; fill: #b91c1c; stroke: #fff; stroke-width: 4; paint-order: stroke; }
.hit:hover rect { fill: rgb(194 65 12 / .07); } .hit.bad rect { fill: rgb(194 65 12 / .2); }
#notes label { display: flex; flex-wrap: wrap; gap: 6px 12px; align-items: center; margin-bottom: 8px; }
#notes b { min-width: 5em; color: var(--mark); }
#notes input { flex: 1 1 260px; font: inherit; padding: 6px 10px; border-radius: 6px; border: 1px solid var(--edge); background: var(--bg); color: var(--ink); }
.feedback { padding: 14px; } textarea { width: 100%; font: inherit; padding: 8px; margin-top: 10px; border-radius: 6px; border: 1px solid var(--edge); background: var(--bg); color: var(--ink); }
[hidden] { display: none !important; }
</style>
</head>
<body><main>
<h1>%TITLE%</h1>
<p>Oben jeweils das Foto mit den Positionen aus der Ground Truth, darunter die Ground Truth neu gesetzt. Tippe auf einen Takt im Foto, wenn etwas nicht stimmt.</p>
<div class="bar">
<label><input type="checkbox" data-toggle="heads" checked> Notenköpfe
<span class="swatch" style="background:var(--filled)"></span>voll <span class="swatch" style="background:var(--hollow)"></span>halb <span class="swatch" style="background:var(--whole)"></span>ganz</label>
<label><input type="checkbox" data-toggle="names"> Notennamen</label>
<label><input type="checkbox" data-toggle="lines" checked> <span class="swatch" style="background:var(--lines)"></span>Notenlinien</label>
<label><input type="checkbox" data-toggle="bars" checked> <span class="swatch" style="background:var(--bars)"></span>Taktstriche</label>
<label>Deckkraft <input type="range" id="opacity" min="0" max="100" value="80"></label>
</div>
%SECTIONS%
<section class="feedback"><h2>Rückmeldung</h2>
<p id="none">Noch kein Takt markiert.</p><div id="notes"></div>
<button id="copy">Rückmeldung kopieren</button><textarea id="out" rows="4" readonly hidden></textarea></section>
</main>
<script>
const data = %DATA%;
const $$ = (q, r = document) => [...r.querySelectorAll(q)];
$$('svg.photo image').forEach((i) => i.setAttribute('href', data.photo));
const toggle = (box) => $$('[data-layer=' + box.dataset.toggle + ']').forEach((g) => (g.style.display = box.checked ? '' : 'none'));
$$('[data-toggle]').forEach((box) => { toggle(box); box.addEventListener('change', () => toggle(box)); });
const opacity = document.getElementById('opacity');
opacity.addEventListener('input', () => document.body.style.setProperty('--opacity', opacity.value / 100));

const notes = document.getElementById('notes');
function mark(g) {
  const bad = g.classList.toggle('bad');
  if (bad) {
    const row = document.createElement('label');
    row.dataset.m = g.dataset.m;
    const b = document.createElement('b');
    b.textContent = 'Takt ' + g.dataset.m;
    const input = document.createElement('input');
    input.placeholder = 'z. B. Bass, 2. Note ist ein A';
    row.append(b, input);
    const order = $$('.hit').map((m) => m.dataset.m);
    const next = $$('label', notes).find((r) => order.indexOf(r.dataset.m) > order.indexOf(row.dataset.m));
    notes.insertBefore(row, next ?? null);
  } else $$('label', notes).find((r) => r.dataset.m === g.dataset.m).remove();
  document.getElementById('none').hidden = notes.children.length > 0;
}
$$('.hit').forEach((g) => {
  g.addEventListener('click', () => mark(g));
  g.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); mark(g); } });
});
document.getElementById('copy').addEventListener('click', async (e) => {
  const rows = $$('label', notes).map((r) => '- Takt ' + r.dataset.m + ': ' + (r.querySelector('input').value || 'stimmt nicht'));
  const text = 'Prüfung „' + data.title + '“: ' + (rows.length ? '\\n' + rows.join('\\n') : 'alles richtig');
  const out = document.getElementById('out');
  out.hidden = false; out.value = text; out.select();
  try { await navigator.clipboard.writeText(text); e.target.textContent = 'Kopiert'; } catch { e.target.textContent = 'Text unten markieren und kopieren'; }
});

const QUARTER = 0.55;
let ctx, stop = null;
$$('.play').forEach((button) => button.addEventListener('click', () => {
  const mine = stop && stop.button === button;
  if (stop) stop();
  if (mine) return;
  ctx ??= new AudioContext();
  ctx.resume();
  const sys = data.systems[button.dataset.system];
  const out = ctx.createGain();
  out.gain.value = 0.16;
  out.connect(ctx.destination);
  const t0 = ctx.currentTime + 0.1;
  for (const [start, dur, midi] of sys.notes) {
    const osc = ctx.createOscillator(), env = ctx.createGain();
    osc.type = 'triangle';
    osc.frequency.value = 440 * 2 ** ((midi - 69) / 12);
    const a = t0 + start * QUARTER, z = a + dur * QUARTER;
    env.gain.setValueAtTime(0, a);
    env.gain.linearRampToValueAtTime(1, a + 0.02);
    env.gain.linearRampToValueAtTime(0.35, Math.max(a + 0.03, z - 0.06));
    env.gain.linearRampToValueAtTime(0, z);
    osc.connect(env).connect(out);
    osc.start(a); osc.stop(z);
  }
  const startOf = Object.fromEntries(sys.measures.map((m) => [m.name, m.start]));
  const heads = $$('ellipse', button.closest('section')).map((el) => ({ el, at: startOf[el.dataset.m] + Number(el.dataset.t) }));
  button.textContent = '■ Stopp';
  let frame;
  const tick = () => {
    const now = (ctx.currentTime - t0) / QUARTER;
    if (now > sys.length) return stop();
    const current = Math.max(...heads.filter((h) => h.at <= now).map((h) => h.at));
    heads.forEach((h) => h.el.classList.toggle('now', h.at === current));
    frame = requestAnimationFrame(tick);
  };
  stop = () => { cancelAnimationFrame(frame); out.disconnect(); heads.forEach((h) => h.el.classList.remove('now')); button.textContent = '▶ Abspielen'; stop = null; };
  stop.button = button;
  tick();
}));
</script>
</body></html>
`;

const $ = (id) => document.getElementById(id);
const { body } = document;
const main = document.querySelector('main');
const sections = [...document.querySelectorAll('section')];
const SVG = 'http://www.w3.org/2000/svg';
const KEY = `segno-review-${body.dataset.number}-${body.dataset.day}`;

// Only the pages around the visible one are drawn, or a phone would run out of memory.
const packed = (kind, id) => document.querySelector(`script[data-${kind}="${id}"]`).textContent;
const unpack = async (text) => {
  const bytes = Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
  return new Response(new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'))).text();
};
const shown = new Set();
async function show(section) {
  shown.add(section);
  section.querySelector('img').src = `data:image/webp;base64,${packed('image', section.id)}`;
  try {
    const drawing = await unpack(packed('svg', section.id));
    if (shown.has(section)) section.querySelector('.notation').innerHTML = drawing;
  } catch (e) {
    $('broken').hidden = false;
    $('broken').textContent = `This browser cannot unpack the drawings (${e.message}). Please open the file in a current version of Chrome, Firefox or Safari.`;
  }
}
function hide(section) {
  shown.delete(section);
  section.querySelector('img').removeAttribute('src');
  section.querySelector('.notation').replaceChildren();
}
const near = new IntersectionObserver((all) => all.forEach((e) => (e.isIntersecting ? show(e.target) : shown.has(e.target) && hide(e.target))), { root: main, rootMargin: '2500px 0px' });
sections.forEach((s) => near.observe(s));

// From only the original over both to only the result. In the middle, the original is gray behind the colored symbols.
const GRAY = 0.45;
function blend(value) {
  const part = value / 50;
  const style = document.documentElement.style;
  $('blend').value = value;
  style.setProperty('--paper', part < 1 ? 1 - (1 - GRAY) * part : GRAY * (2 - part));
  style.setProperty('--drawing', Math.min(1, part));
  body.dataset.look = { 0: 'original', 100: 'notes' }[value] ?? 'both';
  ends.forEach((b) => b.setAttribute('aria-pressed', +b.dataset.end === +value));
}
const ends = document.querySelectorAll('.blend button');
$('blend').oninput = (e) => blend(+e.target.value);
// The second tap goes back to both.
ends.forEach((b) => (b.onclick = () => blend(+$('blend').value === +b.dataset.end ? 50 : +b.dataset.end)));
blend(50);

// Zooming changes the size of the pages only, so that the buttons stay where they are.
const [SMALLEST, LARGEST] = [0.5, 8];
let zoom = 1;
/** The place on a page that is at this point of the screen, or the closest one with the distance to it */
function placeAt(x, y) {
  const rects = sections.map((s) => s.querySelector('.page').getBoundingClientRect());
  const off = (r) => Math.max(r.top - y, y - r.bottom, 0);
  const i = rects.reduce((best, r, k) => (off(r) < off(rects[best]) ? k : best), 0);
  const inside = (v) => Math.min(1, Math.max(0, v));
  const r = rects[i];
  const [across, down] = [inside((x - r.left) / r.width), inside((y - r.top) / r.height)];
  return { page: sections[i].querySelector('.page'), across, down, beside: x - r.left - across * r.width, below: y - r.top - down * r.height };
}
/** Sets the zoom and moves the place to this point of the screen. */
function zoomTo(value, x, y, place = placeAt(x, y)) {
  zoom = Math.min(LARGEST, Math.max(SMALLEST, value));
  document.documentElement.style.setProperty('--zoom', zoom);
  $('fit').textContent = `${Math.round(100 * zoom)}%`;
  const r = place.page.getBoundingClientRect();
  main.scrollLeft += r.left + place.across * r.width + place.beside - x;
  main.scrollTop += r.top + place.down * r.height + place.below - y;
}
const center = () => {
  const r = main.getBoundingClientRect();
  return [r.left + r.width / 2, r.top + r.height / 2];
};
$('smaller').onclick = () => zoomTo(zoom / 1.4, ...center());
$('larger').onclick = () => zoomTo(zoom * 1.4, ...center());
$('fit').onclick = () => zoomTo(1, ...center());
let pinch = null;
const fingers = ({ touches: [a, b] }) => ({ x: (a.clientX + b.clientX) / 2, y: (a.clientY + b.clientY) / 2, wide: Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY) || 1 });
main.addEventListener('touchstart', (e) => {
  if (e.touches.length !== 2) return;
  const f = fingers(e);
  pinch = { ...f, zoom, place: placeAt(f.x, f.y) };
}, { passive: true });
main.addEventListener('touchmove', (e) => {
  if (!pinch || e.touches.length !== 2) return;
  if (e.cancelable) e.preventDefault();
  if (!pinch.next) {
    requestAnimationFrame(() => {
      if (!pinch) return;
      const f = pinch.next;
      pinch.next = null;
      zoomTo((pinch.zoom * f.wide) / pinch.wide, f.x, f.y, pinch.place);
    });
  }
  pinch.next = fingers(e);
}, { passive: false });
for (const end of ['touchend', 'touchcancel']) {
  main.addEventListener(end, () => {
    if (pinch?.next) zoomTo((pinch.zoom * pinch.next.wide) / pinch.wide, pinch.next.x, pinch.next.y, pinch.place);
    pinch = null;
  });
}
// Safari zooms the whole page otherwise.
document.addEventListener('gesturestart', (e) => e.preventDefault());
document.addEventListener('wheel', (e) => {
  if (!e.ctrlKey && !e.metaKey) return;
  e.preventDefault();
  if (main.contains(e.target)) zoomTo(zoom * Math.exp(-Math.max(-60, Math.min(60, e.deltaY)) / 200), e.clientX, e.clientY);
}, { passive: false });

const box = (s) => s.querySelector('.check input');
const marks = (s) => [...s.querySelectorAll('.marks g')];
const plural = (n, word) => `${n} ${word}${n === 1 ? '' : 's'}`;
const total = () => sections.reduce((n, s) => n + marks(s).length, 0);

function report() {
  const checked = sections.filter((s) => box(s).checked).map((s) => s.id);
  const lines = [`segno review ${body.dataset.number}`, `Checked (${checked.length} of ${sections.length}): ${checked.join(', ') || 'none'}`];
  let n = 0;
  for (const s of sections) {
    const all = marks(s);
    if (!all.length) continue;
    lines.push(`${s.id} ${s.dataset.title}`);
    for (const g of all) lines.push(`  ${(g.querySelector('text').textContent = ++n)}. ${g.dataset.x},${g.dataset.y}`);
  }
  return lines.join('\n');
}
function update() {
  sections.forEach((s) => s.classList.toggle('checked', box(s).checked));
  $('text').value = report();
  $('number').textContent = `${sections.filter((s) => box(s).checked).length} of ${sections.length} checked, ${plural(total(), 'mark')}`;
  $('done').textContent = '';
  $('clear').textContent = 'Remove all marks';
  const state = sections.filter((s) => box(s).checked || marks(s).length).map((s) => [s.id, box(s).checked, marks(s).map((g) => [+g.dataset.x, +g.dataset.y])]);
  try {
    localStorage.setItem(KEY, JSON.stringify(state));
  } catch {}
}
function mark(section, x, y) {
  const svg = section.querySelector('svg');
  const r = Math.round(svg.viewBox.baseVal.width / 60);
  const g = document.createElementNS(SVG, 'g');
  Object.assign(g.dataset, { x, y });
  g.innerHTML = `<circle cx="${x}" cy="${y}" r="${r}" stroke-width="${r / 9}"/><text x="${x + r}" y="${y - r * 0.6}" font-size="${r * 1.4}" stroke-width="${r / 6}"></text>`;
  svg.querySelector('.marks').append(g);
}
main.addEventListener('click', (e) => {
  const old = e.target.closest('.marks g');
  const page = e.target.closest('.page');
  if (old) old.remove();
  else if (page) {
    const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(page.querySelector('svg').getScreenCTM().inverse());
    mark(page.closest('section'), Math.round(p.x), Math.round(p.y));
  } else return;
  update();
});
main.addEventListener('change', update);
$('next').onclick = () => {
  const open = sections.filter((s) => !box(s).checked);
  const next = open.find((s) => s.getBoundingClientRect().top > main.getBoundingClientRect().top + 10) ?? open[0];
  if (next) next.scrollIntoView();
  else $('done').textContent = 'All pages are checked.';
};
$('open').onclick = () => {
  const on = $('more').hidden;
  $('more').hidden = !on;
  $('open').setAttribute('aria-expanded', on);
  $('open').textContent = on ? 'Less' : 'More';
};
// Apps that show this page often block the clipboard, so the text itself can always be selected.
$('copy').onclick = async () => {
  const text = $('text');
  if ($('more').hidden) $('open').onclick();
  text.focus({ preventScroll: true });
  text.setSelectionRange(0, text.value.length);
  let copied = false;
  try {
    copied = document.execCommand('copy');
  } catch {}
  if (!copied) {
    try {
      await navigator.clipboard.writeText(text.value);
      copied = true;
    } catch {}
  }
  $('done').textContent = copied ? 'Copied' : 'Copying is blocked here. Hold a finger on the text and choose Copy.';
};
if (navigator.share) {
  $('share').hidden = false;
  $('share').onclick = () =>
    navigator.share({ text: $('text').value }).catch((e) => {
      if (e.name !== 'AbortError') $('done').textContent = 'Sharing is blocked here.';
    });
}
$('clear').onclick = () => {
  if ($('clear').textContent !== 'Really remove all?') {
    if (total()) $('clear').textContent = 'Really remove all?';
    return;
  }
  sections.flatMap(marks).forEach((g) => g.remove());
  update();
};
try {
  for (const [id, checked, places] of JSON.parse(localStorage.getItem(KEY) ?? '[]')) {
    const s = $(id);
    box(s).checked = checked;
    places.forEach(([x, y]) => mark(s, x, y));
  }
} catch {}
update();

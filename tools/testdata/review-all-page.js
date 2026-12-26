const $ = (id) => document.getElementById(id);
const { body } = document;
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
const near = new IntersectionObserver((all) => all.forEach((e) => (e.isIntersecting ? show(e.target) : shown.has(e.target) && hide(e.target))), { rootMargin: '2500px 0px' });
sections.forEach((s) => near.observe(s));

const look = (name) => {
  body.dataset.look = name;
  document.querySelectorAll('.looks button').forEach((b) => b.setAttribute('aria-pressed', b.dataset.look === name));
};
document.querySelectorAll('.looks button').forEach((b) => (b.onclick = () => look(b.dataset.look)));
look('both');
$('paper').oninput = (e) => {
  document.documentElement.style.setProperty('--paper', e.target.value / 100);
  look('both');
};
$('zoom').oninput = (e) => {
  // The same place stays in view.
  const top = sections.find((s) => s.getBoundingClientRect().bottom > 60);
  const share = () => (60 - top.getBoundingClientRect().top) / top.offsetHeight;
  const before = share();
  document.documentElement.style.setProperty('--zoom', e.target.value / 100);
  scrollBy({ top: (before - share()) * top.offsetHeight, behavior: 'instant' });
};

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
document.querySelector('main').addEventListener('click', (e) => {
  const old = e.target.closest('.marks g');
  const page = e.target.closest('.page');
  if (old) old.remove();
  else if (page) {
    const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(page.querySelector('svg').getScreenCTM().inverse());
    mark(page.closest('section'), Math.round(p.x), Math.round(p.y));
  } else return;
  update();
});
document.querySelector('main').addEventListener('change', update);
$('next').onclick = () => {
  const open = sections.filter((s) => !box(s).checked);
  const next = open.find((s) => s.getBoundingClientRect().top > 10) ?? open[0];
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

const root = document.documentElement;
const $ = (id) => document.getElementById(id);
for (const [id, scale] of [['paper', 100], ['ink', 100], ['zoom', 100]]) $(id).oninput = (e) => root.style.setProperty(`--${id}`, e.target.value / scale);
const original = (on) => {
  document.body.classList.toggle('original', on);
  $('flip').setAttribute('aria-pressed', on);
};
$('flip').onclick = () => original(!document.body.classList.contains('original'));
addEventListener('keydown', (e) => {
  if (e.key !== ' ' || e.target.closest('button, input, summary')) return;
  e.preventDefault();
  original(true);
});
addEventListener('keyup', (e) => {
  if (e.key === ' ' && !e.target.closest('button, input, summary')) original(false);
});
for (const box of document.querySelectorAll('details input')) {
  const show = () => document.querySelectorAll(`g[data-layer=${box.value}]`).forEach((g) => (g.style.display = box.checked ? '' : 'none'));
  box.onchange = show;
  show();
}
const marks = () => [...document.querySelectorAll('.marks g')];
const place = (g) => `page ${g.closest('section').dataset.page}: ${g.dataset.x},${g.dataset.y}`;
const count = () => {
  const all = marks();
  all.forEach((g, i) => (g.querySelector('text').textContent = i + 1));
  $('found').hidden = !all.length;
  document.body.classList.toggle('marked', all.length > 0);
  $('number').textContent = all.length === 1 ? '1 mark' : `${all.length} marks`;
  $('text').value = [document.title, ...all.map((g, i) => `${i + 1}. ${place(g)}`)].join('\n');
  $('done').textContent = '';
};
document.querySelector('main').onclick = (e) => {
  const old = e.target.closest('.marks g');
  const svg = e.target.closest('.page')?.querySelector('svg');
  if (old) old.remove();
  else if (svg) {
    const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(svg.getScreenCTM().inverse());
    const [x, y, r] = [p.x, p.y, svg.viewBox.baseVal.width / 60].map(Math.round);
    const g = document.createElementNS('http://www.w3.org/2000/svg', 'g');
    Object.assign(g.dataset, { x, y });
    g.innerHTML = `<circle cx="${x}" cy="${y}" r="${r}"/><text x="${x + r}" y="${y - r * 0.6}" font-size="${r * 1.4}"></text>`;
    svg.querySelector('.marks').append(g);
  }
  count();
};
// Apps that show this page often block the clipboard, so the text itself is always there to be selected.
$('copy').onclick = async () => {
  const text = $('text');
  text.focus();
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
  $('done').textContent = copied ? 'Copied' : 'Copying is blocked here. Hold a finger on the text and choose Copy, or send a screenshot with the numbers.';
};
if (navigator.share) {
  $('share').hidden = false;
  $('share').onclick = () => navigator.share({ text: $('text').value }).catch((e) => {
    if (e.name !== 'AbortError') $('done').textContent = 'Sharing is blocked here.';
  });
}
$('clear').onclick = () => {
  marks().forEach((g) => g.remove());
  count();
};

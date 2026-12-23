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
const marks = () => [...document.querySelectorAll('.marks circle')];
const count = () => {
  $('copy').disabled = !marks().length;
  $('copy').textContent = marks().length ? `Copy ${marks().length} marks` : 'Copy marks';
};
document.querySelector('main').onclick = (e) => {
  const old = e.target.closest('.marks circle');
  const svg = e.target.closest('.page')?.querySelector('svg');
  if (old) old.remove();
  else if (svg) {
    const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(svg.getScreenCTM().inverse());
    const c = document.createElementNS('http://www.w3.org/2000/svg', 'circle');
    for (const [k, v] of [['cx', Math.round(p.x)], ['cy', Math.round(p.y)], ['r', Math.round(svg.viewBox.baseVal.width / 60)]]) c.setAttribute(k, v);
    svg.querySelector('.marks').append(c);
  }
  count();
};
$('copy').onclick = async () => {
  const text = marks().map((c) => `page ${c.closest('section').dataset.page}: ${c.getAttribute('cx')},${c.getAttribute('cy')}`).join('\n');
  try {
    await navigator.clipboard.writeText(`${document.title}\n${text}`);
    $('copy').textContent = 'Copied';
  } catch {
    prompt('Copy this text:', text);
  }
};

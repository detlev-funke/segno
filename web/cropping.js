// Shows an image with the corners of its pages and lets the user move them.

const SVG = 'http://www.w3.org/2000/svg';
const NAMES = ['top left', 'top right', 'bottom right', 'bottom left'];
const KEYS = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };

const element = (name, attributes) => {
  const made = document.createElementNS(SVG, name);
  for (const [key, value] of Object.entries(attributes)) made.setAttribute(key, value);
  return made;
};

/** The corners of an image as a whole. */
const whole = ([w, h]) => [[0, 0], [w, 0], [w, h], [0, h]];
const same = (a, b) => a.every((p, i) => Math.hypot(p[0] - b[i][0], p[1] - b[i][1]) < 1);

/** Do the corners go around once in the same direction, without a dent? */
function isValid(corners) {
  const turns = corners.map(([x, y], i) => {
    const [[ax, ay], [bx, by]] = [corners[(i + 1) % 4], corners[(i + 2) % 4]];
    const [u, v] = [[ax - x, ay - y], [bx - ax, by - ay]];
    return (u[0] * v[1] - u[1] * v[0]) / (Math.hypot(...u) * Math.hypot(...v));
  });
  return turns.every((t) => t > 0.1);
}

/**
 * - `image`: the opened image
 * - `corners`: those of its pages in the pixels of the original, none for the whole image
 * - `isChosen`: the user has already moved them
 * - `find()` promises the ones that are found automatically. `isUsual`: they apply without a choice of the user.
 * - `done(corners)` is called with the choice: like `corners`, or null for what applies without one; without anything if the
 *   user cancels
 */
export function cropping($, image, corners, { find, isUsual, isChosen, done }) {
  const [width, height] = image.original;
  const svg = $('corners');
  const loupe = $('loupe');
  const ended = new AbortController();
  let pages = corners.length ? corners.map((page) => page.map((p) => [...p])) : [whole(image.original)];
  /** The user has not changed what was found. */
  let automatic = isUsual && !isChosen;
  /** [page, corner] */
  let held = null;
  let last = [0, 0];

  $('photoSheet').querySelector('canvas').replaceWith(image.canvas);
  $('photoSheet').style.setProperty('--shape', width / height);
  svg.setAttribute('viewBox', `0 0 ${width} ${height}`);

  /** Pixels of the original in one of the screen */
  const pixel = () => width / (svg.getBoundingClientRect().width || width);
  const isWhole = () => pages.length === 1 && same(pages[0], whole(image.original));

  function show() {
    const unit = pixel();
    const center = (page) => [0, 1].map((k) => page.reduce((sum, p) => sum + p[k], 0) / 4);
    const outside = `M0 0H${width}V${height}H0Z${pages.map((page) => `M${page.join('L')}Z`).join('')}`;
    svg.replaceChildren(element('path', { class: 'outside', d: outside, 'fill-rule': 'evenodd' }));
    pages.forEach((page, i) => {
      svg.append(element('polygon', { class: isValid(page) ? 'edge' : 'edge wrong', points: page.join(' ') }));
      if (pages.length > 1) {
        const [x, y] = center(page);
        const number = element('text', { x, y, 'font-size': 44 * unit, 'stroke-width': 8 * unit });
        number.textContent = i + 1;
        svg.append(number);
      }
      page.forEach(([x, y], k) => {
        const name = `${pages.length > 1 ? `Page ${i + 1}, ` : ''}corner ${NAMES[k]}`;
        const corner = element('g', { class: 'corner', tabindex: 0, role: 'button', 'aria-label': name, 'data-corner': `${i} ${k}` });
        corner.append(element('circle', { class: 'grip', cx: x, cy: y, r: 24 * unit }), element('circle', { class: 'dot', cx: x, cy: y, r: 9 * unit }));
        svg.append(corner);
      });
    });
    $('cropWhole').setAttribute('aria-pressed', isWhole());
    $('cropFound').setAttribute('aria-pressed', automatic);
    $('cropSecond').textContent = pages.length > 1 ? 'Remove page 2' : 'Add a second page';
    $('cropDone').textContent = pages.length > 1 ? 'Read both pages' : 'Read the page';
    $('cropDone').disabled = !pages.every(isValid);
    magnify();
  }

  /** The corner that was moved last, larger: a finger hides it. */
  function magnify() {
    const context = loupe.getContext('2d');
    context.fillStyle = '#888';
    context.fillRect(0, 0, loupe.width, loupe.height);
    const page = pages[last[0]] ?? pages[0];
    const zoom = image.canvas.width / width;
    const [x, y] = page[last[1]].map((v) => v * zoom);
    const part = [loupe.width / 3, loupe.height / 3];
    context.save();
    context.translate(loupe.width / 2, loupe.height / 2);
    context.scale(3, 3);
    context.drawImage(image.canvas, x - part[0], y - part[1], 2 * part[0], 2 * part[1], -part[0], -part[1], 2 * part[0], 2 * part[1]);
    context.restore();
    const at = page.map((p) => [(p[0] * zoom - x) * 3 + loupe.width / 2, (p[1] * zoom - y) * 3 + loupe.height / 2]);
    context.beginPath();
    at.forEach((p) => context.lineTo(...p));
    context.closePath();
    context.lineWidth = 4;
    context.strokeStyle = '#ffb400';
    context.stroke();
  }

  function moveTo([page, corner], x, y) {
    pages[page][corner] = [Math.min(width, Math.max(0, x)), Math.min(height, Math.max(0, y))].map((v) => Math.round(v * 10) / 10);
    automatic = false;
    last = [page, corner];
    show();
  }
  const focus = ([page, corner]) => svg.querySelector(`[data-corner="${page} ${corner}"]`)?.focus();

  const listen = (target, type, action) => target.addEventListener(type, action, { signal: ended.signal });
  const point = (e) => {
    const box = svg.getBoundingClientRect();
    return [((e.clientX - box.left) / box.width) * width, ((e.clientY - box.top) / box.height) * height];
  };
  listen(svg, 'pointerdown', (e) => {
    const [x, y] = point(e);
    // The closest one, because grips can lie on top of each other.
    const near = pages.flatMap((page, i) => page.map((p, k) => [Math.hypot(p[0] - x, p[1] - y), i, k])).sort((a, b) => a[0] - b[0])[0];
    if (e.button || near[0] > 26 * pixel()) return;
    const at = near.slice(1);
    const [px, py] = pages[at[0]][at[1]];
    held = { at, dx: px - x, dy: py - y };
    last = at;
    svg.setPointerCapture(e.pointerId);
    show();
    focus(at);
    e.preventDefault();
  });
  listen(svg, 'pointermove', (e) => {
    if (!held) return;
    const [x, y] = point(e);
    moveTo(held.at, x + held.dx, y + held.dy);
  });
  for (const type of ['pointerup', 'pointercancel']) {
    listen(svg, type, () => {
      if (held) focus(held.at);
      held = null;
    });
  }
  listen(svg, 'focusin', (e) => {
    const at = e.target.dataset?.corner?.split(' ').map(Number);
    if (!at || held) return;
    last = at;
    magnify();
  });
  listen(svg, 'keydown', (e) => {
    const at = e.target.dataset?.corner?.split(' ').map(Number);
    const step = KEYS[e.key];
    if (!at || !step) return;
    e.preventDefault();
    const far = (e.shiftKey ? 20 : 2) * pixel();
    const [x, y] = pages[at[0]][at[1]];
    moveTo(at, x + step[0] * far, y + step[1] * far);
    focus(at);
  });

  listen($('cropWhole'), 'click', () => {
    [pages, automatic, last] = [[whole(image.original)], false, [0, 0]];
    show();
  });
  listen($('cropFound'), 'click', async () => {
    const found = await find();
    if (ended.signal.aborted) return;
    [pages, automatic, last] = [found.length ? found : [whole(image.original)], true, [0, 0]];
    show();
  });
  listen($('cropSecond'), 'click', () => {
    automatic = false;
    last = [0, 0];
    if (pages.length > 1) pages.pop();
    else pages = doubled(pages[0]);
    show();
  });
  listen($('cropDone'), 'click', () => close(automatic && isUsual ? null : isWhole() ? [] : pages));
  listen($('cropCancel'), 'click', () => close());

  /** Two pages instead of one: its halves, or the one beside it if it is taller than wide. */
  function doubled(page) {
    const [a, b, c, d] = page;
    const middle = (p, q) => [0, 1].map((k) => (p[k] + q[k]) / 2);
    const across = Math.hypot(b[0] - a[0], b[1] - a[1]) >= Math.hypot(d[0] - a[0], d[1] - a[1]);
    if (across) {
      const [top, bottom] = [middle(a, b), middle(d, c)];
      return [[a, top, bottom, d], [[...top], b, c, [...bottom]]];
    }
    const beside = [1, -1].map((sign) => {
      const by = [0, 1].map((k) => (sign * (b[k] - a[k] + c[k] - d[k])) / 2);
      return page.map((p) => [Math.min(width, Math.max(0, p[0] + by[0])), Math.min(height, Math.max(0, p[1] + by[1]))]);
    });
    const area = (q) => Math.abs(q.reduce((sum, p, i) => sum + p[0] * q[(i + 1) % 4][1] - q[(i + 1) % 4][0] * p[1], 0) / 2);
    const [right, left] = beside.map(area);
    if (Math.max(right, left) > 0.2 * area(page)) return right >= left ? [page, beside[0]] : [beside[1], page];
    const [first, second] = [middle(a, d), middle(b, c)];
    return [[a, b, second, first], [[...first], [...second], c, d]];
  }

  function close(...choice) {
    if (ended.signal.aborted) return;
    ended.abort();
    done(...choice);
  }
  const resized = new ResizeObserver(() => show());
  resized.observe(svg);
  ended.signal.addEventListener('abort', () => resized.disconnect());
  show();
  return { close: () => close() };
}

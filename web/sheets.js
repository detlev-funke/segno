// Takes the pages out of images: finds them on photos, cuts them out of the original and straightens them.

/** Larger images only take longer. */
const MAX_SIDE = 3500;

const drawing = (width, height) => {
  const canvas = Object.assign(document.createElement('canvas'), { width, height });
  return { canvas, context: canvas.getContext('2d', { willReadFrequently: true }) };
};

function grayOf(data) {
  const gray = new Uint8Array(data.length / 4);
  for (let i = 0; i < gray.length; i++) gray[i] = (data[4 * i] * 54 + data[4 * i + 1] * 183 + data[4 * i + 2] * 19) >> 8;
  return gray;
}

/** A part of an image on white paper, in another size. */
function drawn(source, [x, y, w, h], [width, height]) {
  const { canvas, context } = drawing(width, height);
  // Otherwise some browsers only take a few of the pixels, and thin lines break.
  context.imageSmoothingQuality = 'high';
  context.fillStyle = '#fff';
  context.fillRect(0, 0, width, height);
  context.drawImage(source, x, y, w, h, 0, 0, width, height);
  return { canvas, data: context.getImageData(0, 0, width, height).data };
}

/**
 * An image that was opened: { canvas, gray, width, height } in the size that is enough to look at it, and `original`: its real
 * size. `source` is only there until `close`.
 */
export async function openImage(file) {
  const bitmap = await createImageBitmap(file).catch(() => {
    throw new Error('This file is not an image the browser can open. Try a PNG, JPEG or PDF.');
  });
  const original = [bitmap.width, bitmap.height];
  const scale = Math.min(1, MAX_SIDE / Math.max(...original));
  const [width, height] = original.map((v) => Math.max(1, Math.round(v * scale)));
  const { canvas, data } = drawn(bitmap, [0, 0, ...original], [width, height]);
  return { source: bitmap, original, canvas, blob: file instanceof Blob ? file : null, gray: grayOf(data), width, height, close: () => bitmap.close() };
}

/** The same for a page of a PDF. */
export function openGray({ gray, width, height }) {
  const { canvas, context } = drawing(width, height);
  const pixels = new ImageData(width, height);
  for (let i = 0; i < gray.length; i++) pixels.data.set([gray[i], gray[i], gray[i], 255], 4 * i);
  context.putImageData(pixels, 0, 0);
  return { source: canvas, original: [width, height], canvas, gray, width, height, close: () => {} };
}

/**
 * How to cut the pages out of an image. `corners`: those of each page, in the pixels of the original and in the order top left,
 * top right, bottom right, bottom left; an empty list for the whole image, null to look for them.
 */
export async function cutsOf({ gray, width, height, original }, worker, corners) {
  const { cuts } = await worker.ask({ gray, width, height, original, corners });
  return cuts;
}

/** The pages of an image: { canvas, blob, gray, width, height, corners }. `corners`: where they are on the original */
export async function pagesOf(image, worker, corners) {
  const pages = [];
  for (const cut of await cutsOf(image, worker, corners)) pages.push(await pageOf(image, worker, cut));
  return pages;
}

async function pageOf(image, worker, cut) {
  const [width, height] = cut.size;
  if (!cut.page) {
    const [w, h] = image.original;
    const corners = [[0, 0], [w, 0], [w, h], [0, h]];
    const same = width === image.width && height === image.height;
    const { canvas, gray } = same ? image : shrunk(image.source, [0, 0, w, h], cut.size);
    return { canvas, blob: image.blob, gray, width, height, corners };
  }
  const { data } = drawn(image.source, cut.region, cut.drawn);
  const { pixels } = await worker.ask({ cut, pixels: data }, [data.buffer]);
  const { canvas, context } = drawing(width, height);
  context.putImageData(new ImageData(new Uint8ClampedArray(pixels.buffer), width, height), 0, 0);
  return { canvas, gray: grayOf(pixels), width, height, corners: cut.page };
}

function shrunk(source, region, size) {
  const { canvas, data } = drawn(source, region, size);
  return { canvas, gray: grayOf(data) };
}

/** Adds to what was found on a page how large it is, and where it is on the original. `turns`: quarter turns clockwise */
export function placed(found, { width, height, corners }, turns, image) {
  const upright = corners.map((_, i) => corners[(i - turns + 4) % 4]);
  return Object.assign(found, turns % 2 ? { width: height, height: width } : { width, height }, { image, corners: upright });
}

/** Where a place on a page that was read is on its image, in the pixels of the image. */
export function onImage({ width, height, corners: [a, b, c, d] }, x, y) {
  const [u, v] = [x / width, y / height];
  const cross = (p, q) => p[0] * q[1] - p[1] * q[0];
  const minus = (p, q) => [p[0] - q[0], p[1] - q[1]];
  const [r, s] = [minus(b, c), minus(d, c)];
  const t = minus(minus(a, b), minus(d, c));
  const [g, h] = [cross(t, s) / cross(r, s), cross(r, t) / cross(r, s)];
  return [0, 1].map((k) => ((b[k] - a[k] + g * b[k]) * u + (d[k] - a[k] + h * d[k]) * v + a[k]) / (g * u + h * v + 1));
}

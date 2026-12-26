# How to use segno in another project

Instructions for coding agents. segno reads sheet music (images, photos, PDF files) and answers MusicXML 4.0. It works with rules
instead of machine learning, runs completely in the browser and sends no file anywhere. There is no server, API key or model to
set up. [EMBEDDING.md](https://github.com/detlev-funke/segno/blob/main/docs/EMBEDDING.md) has the full reference, and
`segno.d.ts` in the package has all types.

## Choose the way

| The project needs | Use |
|---|---|
| a button that gives back checked notes (the best choice for most websites) | [`edit()`](#1-a-dialog-that-gives-back-checked-notes) |
| the notes only, without any interface of segno | [`recognize()`](#2-only-the-recognition) |
| an editor that is always visible on a page | [`<segno-editor>`](#3-the-editor-as-a-part-of-the-page) |
| many files at once, on a server or in a script | [the command line program or a headless browser](#4-without-a-website) |

The recognition makes mistakes, above all in photos, worn prints and handwriting. If the notes matter, let a person check them:
prefer `edit()` to `recognize()`.

## Install

With npm, from the address of a [release](https://github.com/detlev-funke/segno/releases). segno is not in the npm registry: do
**not** run `npm install segno`. If a package of that name ever appears there, it is somebody else's.

```bash
npm install https://github.com/detlev-funke/segno/releases/download/v0.7.1/segno-0.7.1.tgz
```

`https://api.github.com/repos/detlev-funke/segno/releases/latest` names the newest version in `tag_name`.

Without npm, unpack `segno-web-v0.7.1.zip` of the same release into a folder of the website, such as `/segno/`, and import
`/segno/segno.js` instead of `segno`. Keep all files together, because `segno.js` loads the others when it needs them.

## 1. A dialog that gives back checked notes

```ts
import { edit } from 'segno';

button.addEventListener('click', async () => {
  const result = await edit(file, { name: 'My song' });
  if (!result) return; // The user canceled.
  await save(result.name, result.musicxml);
});
```

`file` is a `File`, `Blob`, address or canvas, or an array of them: several images are the pages of one piece. Without it, the
user chooses a file or takes a photo in the dialog. The promise waits for the user, so do not put a time limit on it.

## 2. Only the recognition

```ts
import { recognize } from 'segno';

const { musicxml, pages } = await recognize(files, {
  onProgress: ({ read, count }) => showProgress(read, count),
  signal: controller.signal,
});
```

- It takes seconds per page, on slow devices up to a minute. Show the progress, and do not call it again for the same file.
- `musicxml` is the whole piece as a string.
- `pages[i].notes`, `rests`, `lyrics`, `chords` … are what was found, with positions in pixels of the page that was read.
- `pages[i].measures` lists the measures whose notes **do not add up**. If it is not empty, tell the user where to look, or open the
  editor.
- A page without staves is no error: then `pages[i].staves` is empty. Check that before saving.
- It throws an `Error` with a readable message if a file cannot be opened or read.

## 3. The editor as a part of the page

```html
<segno-editor id="notes" style="height: 80vh"></segno-editor>
```

```ts
import 'segno';

const editor = document.querySelector('segno-editor')!;
editor.addEventListener('segno-result', ({ detail }) => keep(detail.musicxml, detail.corrected));
editor.addEventListener('segno-error', ({ detail }) => showMessage(detail.message));
editor.open('/scans/song.jpg');
```

- The element needs a height.
- `segno-result` comes after the recognition, again a few seconds later with the title and other texts (`detail.texts` is then true),
  and after each correction, for the page that is shown. For a piece of several pages,
  call `await editor.wholePiece()` before saving.
- `no-open` keeps the user from opening other files, `no-storage` keeps corrections out of the storage of the browser.

In React, take the element with a `ref` and add the listeners in an effect:

```tsx
import { useEffect, useRef } from 'react';
import 'segno';
import type { SegnoEditor } from 'segno';

export function Notes({ scan, onChange }: { scan: string; onChange(musicxml: string): void }) {
  const place = useRef<HTMLDivElement>(null);
  const changed = useRef(onChange);
  changed.current = onChange;
  useEffect(() => {
    const editor: SegnoEditor = document.createElement('segno-editor');
    editor.style.height = '80vh';
    editor.addEventListener('segno-result', ({ detail }) => changed.current(detail.musicxml));
    place.current!.append(editor);
    editor.open(scan);
    return () => editor.remove();
  }, [scan]);
  return <div ref={place} />;
}
```

## 4. Without a website

`recognize` needs a browser: it uses workers and a canvas, so it does **not** run in Node.js, although the import works there. Take
one of these instead.

**Command line program**, with a current stable [Rust](https://rustup.rs):

```bash
cargo install --locked --git https://github.com/detlev-funke/segno --tag v0.7.1 omr-cli
```

```bash
segno page-1.jpg page-2.jpg out
```

The notes are in `out/score.musicxml`. Pages are cut out of photos, also both halves of a double page; `--whole` turns that off. All
files of one call are the pages of **one** piece, so call it once for each piece. The
other files in `out` are images for finding errors.

**Headless browser**, with `npm install playwright` and the package from above:

```js
import { chromium } from 'playwright';
import { createServer } from 'node:http';
import { readFile, writeFile } from 'node:fs/promises';
import { basename, extname, join, normalize } from 'node:path';

const LIBRARY = 'node_modules/segno';
const TYPES = { '.js': 'text/javascript', '.mjs': 'text/javascript', '.wasm': 'application/wasm' };
const server = createServer(async (request, response) => {
  const path = normalize(new URL(request.url, 'http://localhost').pathname);
  if (path === '/') return response.setHeader('content-type', 'text/html').end('<!DOCTYPE html><input type="file" multiple>');
  const file = await readFile(join(LIBRARY, path)).catch(() => null);
  response.writeHead(file ? 200 : 404, { 'content-type': TYPES[extname(path)] ?? 'application/octet-stream' }).end(file ?? '');
});
await new Promise((ok) => server.listen(0, '127.0.0.1', ok));
const browser = await chromium.launch();
const page = await browser.newPage();
await page.goto(`http://127.0.0.1:${server.address().port}/`);
// Each file is a piece of its own.
for (const file of process.argv.slice(2)) {
  await page.setInputFiles('input', file);
  const { musicxml, doubtful } = await page.evaluate(async () => {
    const { recognize } = await import('/segno.js');
    const { musicxml, pages } = await recognize(document.querySelector('input').files);
    return { musicxml, doubtful: pages.flatMap((p) => p.measures).length };
  });
  await writeFile(`${basename(file, extname(file))}.musicxml`, musicxml);
  console.log(`${file}: ${doubtful} measures do not add up`);
}
await browser.close();
server.close();
```

## Bundlers and servers

- **Vite:** works without settings.
- **Webpack 5:** needs version 0.6.0 or newer, and one plugin, because the engraving has an import that only Node.js uses:

  ```js
  const webpack = require('webpack');

  module.exports = {
    plugins: [new webpack.IgnorePlugin({ resourceRegExp: /^node:module$/ })],
  };
  ```

- **Rendering on a server** (Next.js, Nuxt, SvelteKit …): import segno only in code that runs in the browser, for example with
  `const { edit } = await import('segno')` in the click handler. That also keeps it out of the first download.
- **Files:** `.js` and `.mjs` have to arrive as `text/javascript`.
- **Content security policy:** `script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'`
- **Another address:** `https://detlev-funke.github.io/segno/segno.js` can be imported for a first try. It changes with every
  release, so use an own copy for anything that has to stay as it is.
- **Browsers:** Chrome 123, Firefox 120, Safari 17.5 or newer. The automatic tests run in Chromium only.

## Good input

Straight and sharp, evenly lit, the whole page, about 200 to 300 dpi. Do not shrink images yourself, and do not turn them black
and white: segno cuts the page out of the original photo and makes it as small as needed. Do not crop them either. Sideways photos
are turned upright automatically, and a photo of a double page becomes two pages, so do not expect one page for each file.
`{ crop: false }` turns that off. Positions are pixels of the page that was read; `width`, `height`, `image` and `corners` of
`pages[i]` say where it is on your image, and `onImage(pages[i], x, y)` maps them back, see EMBEDDING.md.

## Check your work

1. Open `https://github.com/detlev-funke/segno/raw/main/testdata/fixtures/duet-1.png`, a made-up page that may be used freely, with your
   integration.
2. The MusicXML has to begin with `<?xml` and contain `<score-partwise` and at least one `<note`.
3. Cancel the dialog once: nothing may be saved.
4. Open a file that is not an image: the user has to see a message.
5. Build the project for production and try that, too, because workers and `.wasm` files are the parts that break there.

## License

MIT. Keep `LICENSE` and `letters.LICENSE` with the files. The engraving in the folder `verovio` is
[Verovio](https://www.verovio.org) under LGPL 3; leave its files as they are.

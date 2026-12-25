# segno in another website

segno is a JavaScript library without dependencies on a framework. Everything runs in the browser of the visitor; no file is
sent anywhere.

## Getting it

Each [release](https://github.com/detlev-funke/segno/releases) has the library in two forms:

- **As a folder:** unpack `segno-web-….zip` and put it on your web server, for example as `/segno/`.
- **For npm:** install the package from the address of the release.

```bash
npm install https://github.com/detlev-funke/segno/releases/download/v0.5.0/segno-0.5.0.tgz
```

`https://detlev-funke.github.io/segno/segno.js` works from other websites, too, and is good for a first try. It always is the
newest version, so use a copy of your own for anything that has to stay as it is.

[Three examples](https://detlev-funke.github.io/segno/embedding.html) show the ways to use it on one page.
[HOWTO-AGENTS.md](https://github.com/detlev-funke/segno/blob/main/docs/HOWTO-AGENTS.md) is a short guide for coding agents, also with
React, Webpack and use without a website.

## A dialog that gives back the notes

```js
import { edit } from '/segno/segno.js';

const result = await edit(file);
if (result) save(result.musicxml);
```

The editor opens on top of the website. The promise is fulfilled once the user is content with the notes, with all corrections, or
with `null` if the user cancels. Without a file, the user opens one or takes a photo there.

## Only the recognition

```html
<input type="file" id="scan" accept="image/*,application/pdf" multiple>
<script type="module">
  import { recognize } from '/segno/segno.js';

  document.getElementById('scan').addEventListener('change', async (e) => {
    const { musicxml, pages } = await recognize(e.target.files, {
      onProgress: ({ read, count }) => console.log(`${read} of ${count} pages`),
    });
    console.log(musicxml, pages[0].notes.length);
  });
</script>
```

`recognize` takes files, addresses and canvases, one or several. Several images are the pages of one piece. An `AbortSignal` as
`signal` stops it.

## The editor as a part of the page

```html
<style>
  segno-editor { height: 80vh; --cover: #7a1f3d }
</style>
<segno-editor id="notes"></segno-editor>
<script type="module">
  import '/segno/segno.js';

  const editor = document.getElementById('notes');
  editor.addEventListener('segno-result', (e) => console.log(e.detail.musicxml));
  editor.open('/scans/song.jpg');
</script>
```

| Attribute | Effect |
|---|---|
| `no-open` | The website chooses the files with `open()`; the user cannot open others. |
| `no-storage` | Corrections are not kept in the storage of the browser. |
| `whole-page` | Keys, dropped files and pasted files are taken from anywhere on the page, not only from the editor. |

| Method or property | |
|---|---|
| `open(source, { name })` | Opens a file, an address or a canvas, or several of them as the pages of one piece |
| `musicxml`, `page` | Notes of the page that is shown, with all corrections, and everything that was found on it |
| `pageIndex`, `pageCount`, `showPage(index)` | The page that is shown, counted from 0 |
| `wholePiece()` | Reads the pages that are still missing and promises the MusicXML of all pages |

| Event | `event.detail` |
|---|---|
| `segno-open` | `name` of the piece that is being opened |
| `segno-result` | `musicxml`, `page`, `index`, `count` and `corrected`, after the recognition and after each correction |
| `segno-error` | `message` |
| `segno-download` | `musicxml` and `name`; `preventDefault()` keeps the browser from saving the file, for example to send it to your server |

The new notes are drawn on top of the original, each symbol in its printed place, and can be changed there. The user can fade the
original or hide it, or see the notes in a new layout.

The editor needs a height. Its styles and those of the website do not touch each other; the colors are custom properties such as
`--cover`, `--panel`, `--desk` and `--ink`, listed at the top of `web/template.js`. It is dark only if the website allows that with
`color-scheme`. Below a width of 760 pixels, the panel moves under the page. An element between the tags, such as a heading, is
shown in the bar.

## Requirements

- Browsers from 2024 on: Chrome 123, Firefox 120, Safari 17.5
- Webpack needs `new webpack.IgnorePlugin({ resourceRegExp: /^node:module$/ })`; Vite works without settings.
- The web server has to send `.js` and `.mjs` files as JavaScript.
- With a content security policy, allow `script-src 'wasm-unsafe-eval'` and `style-src 'unsafe-inline'`. If the files come from
  another address, also allow that address in `script-src` and `connect-src`, and `worker-src blob:`. That server has to send
  `Access-Control-Allow-Origin`.
- The recognition has 4.6 MB. The reader of PDF files (5.4 MB) and the engraving (8.2 MB) are only loaded when needed. If the
  web server compresses the files, all of them together take about 7 MB.

## License

segno has the MIT license, see `LICENSE`: keep it with the files. These parts have licenses of their own:

The engraving is [Verovio](https://www.verovio.org), LGPL 3, unchanged in the folder `verovio`. PDF files are drawn by
[hayro](https://github.com/LaurenzV/hayro), Apache 2.0 or MIT. The shapes of symbols and letters come from
[Leipzig](https://github.com/rism-digital/leipzig) and other fonts under the SIL Open Font License, see `letters.LICENSE`.

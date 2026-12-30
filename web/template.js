// Look and structure of the editor. They live in its shadow root, so that they and the styles of a website do not mix.
// The colors at the top can be set from outside, for example `segno-editor { --cover: #7a1f3d }`.
export const STYLE = `
:host{display:block;height:min(90vh,900px);container-type:size;--desk:light-dark(#c9d8e8,#0d1c2e);--cover:light-dark(#1f4e86,#173a66);--on-cover:#fff;--panel:light-dark(#fff,#14283f);--ink:light-dark(#10202f,#e8eff7);--soft:light-dark(#50647a,#a5b7ca);--line:light-dark(#c3cfdc,#2d455f);--hot:#d8432b;
--notes:#0a8f4a;--values:#d8432b;--rests:#a2600a;--accidentals:#c0179f;--dynamics:#087f94;--directions:#7c5a10;--articulations:#a3245c;--fingerings:#4a6070;--barlines:#2563eb;--measures:#e11d1d;--staves:#5b8def;--signatures:#6d4bd8;--changes:#6d4bd8;--curves:#6b7d00;--hairpins:#0b6e4f;--octaves:#0f5f8c;--pedallines:#0a6f7a;--trilllines:#8a2f7a;--lyrics:#7a3db8;--texts:#94356f;--chords:#b0470e;--endings:#94620a;--jumps:#9a3324;--keychanges:#6d4bd8}
*{box-sizing:border-box;min-width:0}
:host([hidden]){display:none}
#app{height:100%;background:var(--desk);color:var(--ink);font:16px/1.5 "Avenir Next","Segoe UI",system-ui,sans-serif;display:grid;grid-template:auto minmax(0,1fr)/minmax(0,1fr) 320px}
header{grid-column:1/-1;background:var(--cover);color:var(--on-cover);display:flex;flex-wrap:wrap;align-items:center;gap:10px 14px;padding:12px max(16px,env(safe-area-inset-right)) 12px max(16px,env(safe-area-inset-left))}
:host([no-open]) #open{display:none}
button,select,.file{font:inherit;min-height:44px;border-radius:6px;border:1px solid transparent;padding:0 16px;cursor:pointer;display:inline-flex;align-items:center}
.file{background:#fff;color:#123a69;font-weight:600}
.file:focus-within,:focus-visible{outline:3px solid #ffc83d;outline-offset:2px}
.file input{position:absolute;opacity:0;width:1px;height:1px}
select{background:#ffffff22;color:#fff;border-color:#ffffff66;max-width:100%}
select option{color:#10202f;background:#fff}
main{overflow:auto;padding:20px;position:relative}
main.drag{outline:4px dashed var(--hot);outline-offset:-10px}
#sheet{position:relative;margin:auto;background:#fff;box-shadow:0 6px 24px #0003;max-width:1500px;transition:none}
#sheet img,#sheet svg{display:block;width:100%;height:auto}
#sheet svg{position:absolute;inset:0;height:100%}
#photoSheet{display:none;position:relative;margin:0 auto;max-width:calc(100cqh*var(--shape))}
#photoSheet canvas{display:block;width:100%;height:auto}
#corners{position:absolute;inset:0;width:100%;height:100%;overflow:visible;user-select:none;-webkit-user-select:none}
#corners .outside{fill:#0009}
#corners .edge{fill:none;stroke:#ffb400;stroke-width:3;vector-effect:non-scaling-stroke}
#corners .wrong{stroke:#ff4a30}
#corners text{fill:#ffb400;stroke:#10202f;paint-order:stroke;text-anchor:middle;dominant-baseline:central;font-family:system-ui,sans-serif;font-weight:700;pointer-events:none}
#corners .corner{cursor:move;outline:none}
#corners .grip{fill:#ffb400;fill-opacity:.22}
#corners .dot{fill:#ffb400;stroke:#10202f;stroke-width:2;vector-effect:non-scaling-stroke}
#corners .corner:focus .grip{fill-opacity:.6}
#corners .corner:focus-visible .grip{stroke:#fff;stroke-width:3;vector-effect:non-scaling-stroke}
#cropPanel{display:none}
.cropping #photoSheet,.cropping #cropPanel{display:block}
.cropping main>:not(#photoSheet),.cropping aside>:not(#cropPanel){display:none!important}
.cropping main{padding:28px;container-type:size;touch-action:none}
#loupe{display:block;width:240px;max-width:100%;border-radius:6px;margin:0 0 12px}
#cropPanel [aria-pressed=true]{background:var(--cover);color:var(--on-cover);border-color:transparent;font-weight:600}
#engraved{position:relative;touch-action:manipulation;user-select:none;-webkit-user-select:none;background:#fff;color:#000;margin:auto;max-width:1500px;box-shadow:0 6px 24px #0003;padding:2%}
#engraved svg{display:block;width:100%;height:auto}
#engraved svg.preview,#engraved svg.frame{position:absolute;inset:0;width:100%;height:100%;pointer-events:none}
#engraved .frame rect{fill:#ffb400;fill-opacity:.16;stroke:#ffb400;stroke-width:2}
#engraved[data-tool]:not([data-tool=""]),#engraved[data-tool]:not([data-tool=""]) *{cursor:crosshair}
#engraved .slur,#engraved .tie,#engraved .syl{cursor:pointer}
#engraved .syl{pointer-events:bounding-box}
#engraved .artic,#engraved .fermata,#engraved .arpeg,#engraved .trill,#engraved .fing,#engraved .dynam,#engraved .breath,#engraved .pedal,#engraved .hairpin,#engraved .octave,#engraved .harm,#engraved .dir,#engraved .tempo,#engraved .reh,#engraved .repeatMark,#engraved .voltaBracket,#engraved .barLine,#engraved .clef,#engraved .keySig,#engraved .meterSig{cursor:pointer;pointer-events:bounding-box}
#engraved .on{touch-action:none;cursor:move}
.sure #overlay [style*="--sure"]{stroke:var(--sure)}
.sure #layer-notes>*,.sure #layer-rests>*,.sure #layer-signatures>*,.sure #layer-changes>*,.sure #layer-accidentals>*,.sure #layer-dynamics>*,.sure #layer-pedallines>*,.sure #layer-directions>*,.sure #layer-articulations>*,.sure #layer-fingerings>*,.sure #layer-lyrics>*,.sure #layer-texts>*,.sure #layer-chords>*,.sure #layer-jumps>*,.sure #layer-keychanges>*,.sure #layer-endings text{fill:var(--sure)}
#layer-lyrics rect,#layer-texts rect,#layer-chords rect,#layer-directions rect,#layer-fingerings rect,#layer-jumps rect,#layer-keychanges rect{fill-opacity:.14}
#layer-endings text{fill:var(--endings);stroke:none;font-family:system-ui,sans-serif;font-weight:600}
#layer-jumps text,#layer-directions text,#layer-fingerings text,#layer-keychanges text,#layer-lyrics text,#layer-texts text,#layer-chords text{stroke:none;text-anchor:middle;font-family:system-ui,sans-serif;font-weight:600}
#notation{display:none}
#app:is([data-look=both],[data-look=notes]) #notation{display:inline}
#app:is([data-look=both],[data-look=notes]) #overlay>[id^=layer-]{display:none!important}
#notation>g{--c:#000;fill:var(--c);stroke:var(--c);color:var(--c);font-family:"Times New Roman",Times,Tinos,serif}
#notation :is(text,polygon,path:not([fill=none]),circle:not([fill=none])){stroke:none}
#notation polyline{fill:none}
[data-look=both] #notation>[data-layer=notes]{--c:var(--notes)}
[data-look=both] #notation>[data-layer=rests]{--c:var(--rests)}
[data-look=both] #notation>[data-layer=accidentals]{--c:var(--accidentals)}
[data-look=both] #notation>[data-layer=dynamics]{--c:var(--dynamics)}
[data-look=both] #notation>[data-layer=directions]{--c:var(--directions)}
[data-look=both] #notation>[data-layer=articulations]{--c:var(--articulations)}
[data-look=both] #notation>[data-layer=fingerings]{--c:var(--fingerings)}
[data-look=both] #notation>[data-layer=barlines]{--c:var(--barlines)}
[data-look=both] #notation>[data-layer=staves]{--c:var(--staves)}
[data-look=both] #notation>[data-layer=signatures]{--c:var(--signatures)}
[data-look=both] #notation>[data-layer=curves]{--c:var(--curves)}
[data-look=both] #notation>[data-layer=hairpins]{--c:var(--hairpins)}
[data-look=both] #notation>[data-layer=octaves]{--c:var(--octaves)}
[data-look=both] #notation>[data-layer=pedallines]{--c:var(--pedallines)}
[data-look=both] #notation>[data-layer=trilllines]{--c:var(--trilllines)}
[data-look=both] #notation>[data-layer=lyrics]{--c:var(--lyrics)}
[data-look=both] #notation>[data-layer=texts]{--c:var(--texts)}
[data-look=both] #notation>[data-layer=chords]{--c:var(--chords)}
[data-look=both] #notation>[data-layer=measures]{--c:var(--measures)}
[data-look=both] #notation>[data-layer=repeats]{--c:var(--endings)}
#notation>[data-layer=measures]{--c:var(--measures);fill-opacity:.14}
.sure #notation g[style]{fill:var(--sure);stroke:var(--sure);color:var(--sure)}
#finish{display:flex;gap:8px;margin-left:auto}
#finish button{background:transparent;color:inherit;border-color:#ffffff88}
#finish #done{background:#fff;color:#123a69;font-weight:600}
#finish #done:disabled{opacity:.5;cursor:default}
#selection .link{stroke:#ffb400;stroke-width:4;stroke-dasharray:10 8;pointer-events:none}
.sure #engraved .graded{fill:var(--sure);color:var(--sure)}
#scale{display:block;height:10px;border-radius:5px;margin:2px 0 4px;background:linear-gradient(90deg,rgb(200 30 30),rgb(217 130 0),rgb(20 105 190))}
.ends{display:flex;justify-content:space-between;font-size:14px;color:var(--soft);margin:0 0 10px}
.layer.check{--c:var(--cover);border:0;margin-bottom:8px}
[hidden]{display:none!important}
.tabs{display:flex;flex-wrap:wrap;gap:1px;background:var(--line);border:1px solid var(--line);border-radius:6px;margin:0 0 14px;padding:0;overflow:hidden}
.tabs legend{float:left;width:100%;background:var(--panel);padding:0 0 6px;margin:0}
#toolList{border:0;background:none;gap:6px;border-radius:0;overflow:visible;margin-bottom:4px}
.tabs label{position:relative;flex:1 1 auto;display:flex;align-items:center;justify-content:center;min-height:44px;padding:0 10px;cursor:pointer;background:var(--panel)}
#toolList label{border:1px solid var(--line);border-radius:6px}
.tabs input{position:absolute;opacity:0}
.tabs label:has(:checked){background:var(--cover);color:var(--on-cover);font-weight:600}
.tabs label:has(:focus-visible){outline:3px solid #ffc83d;outline-offset:-3px}
aside button{background:transparent;color:var(--ink);border-color:var(--line);justify-content:center;padding:0 12px}
aside button:hover:not(:disabled){border-color:var(--ink)}
aside button:disabled{opacity:.45;cursor:default}
aside button.wide{width:100%;margin:0 0 14px}
aside button.main{background:var(--cover);color:var(--on-cover);font-weight:600}
aside button.delete{color:light-dark(#b3261e,#ff9d8f)}
.row{display:flex;flex-wrap:wrap;gap:6px;margin:0 0 10px}
.row button{flex:1 1 auto}
.field{display:block;margin:0 0 10px}
.field>span{display:block;font-size:14px;color:var(--soft);margin-bottom:2px}
.field select,.field input{width:100%;min-height:44px;font:inherit;color:var(--ink);background:var(--panel);border:1px solid var(--line);border-radius:6px;padding:0 10px}
.choice{display:flex;gap:4px}
.choice button{flex:1 1 0;padding:0 2px}
.choice [aria-pressed=true]{background:var(--cover);color:var(--on-cover);border-color:transparent;font-weight:600}
.what{margin:0 0 10px;color:var(--soft)}
.warning{margin:0 0 10px;color:light-dark(#b3261e,#ff9d8f)}
#layer-chords .unknown{fill:#c81e1e;stroke:#c81e1e;stroke-dasharray:5 4}
.what strong{display:block;color:var(--ink);font-size:18px}
#info{border-top:1px solid var(--line);padding-top:12px;margin:0 0 4px}
#original{width:100%;border-radius:6px;margin:0 0 12px;background:#fff}
#overlay{cursor:default;touch-action:manipulation;user-select:none;-webkit-user-select:none}
#overlay[data-tool]:not([data-tool=""]){cursor:crosshair}
#overlay[data-tool=staves],#selection *{touch-action:none}
#overlay g:not(#selection){pointer-events:none}
#selection .outline{fill:none;stroke:#ffb400;stroke-width:5;paint-order:stroke}
#selection g.outline{stroke-width:4}
#selection .grip{fill:transparent;stroke:transparent;cursor:move;pointer-events:all}
#ghost .arch,.preview .arch{fill:none;stroke:#ffb400;stroke-opacity:.8;stroke-linecap:round}
#selection g.grip{fill:none;pointer-events:stroke}
#selection .handle{fill:#ffb400;stroke:#10202f;stroke-width:2;cursor:move;pointer-events:all}
#ghost,.preview{fill:#ffb400;fill-opacity:.55;stroke:#8a5a00;stroke-width:2}
#ghost .label,.preview .label{fill:#10202f;fill-opacity:1;stroke:#fff;stroke-width:6;paint-order:stroke;font-family:system-ui,sans-serif;font-weight:700}
#engraved g.note,#engraved g.rest,#engraved g.mRest{cursor:pointer;pointer-events:bounding-box}
#engraved .doubt{fill:#d8432b;color:#d8432b}
#app:not(.sure) #engraved :is(.syl,.harm,.dir,.tempo,.reh):not(.on){fill:#000}
#engraved :is(.syl,.harm,.dir,.tempo,.reh):not(.on){stroke:none!important}
#engraved .on,#engraved .doubt.on{fill:#0b63d6;color:#0b63d6;stroke:#0b63d6;stroke-width:30}
.sure #engraved .on{fill:#10202f;color:#10202f;stroke:#ffb400;stroke-width:60;paint-order:stroke}
aside{position:relative;background:var(--panel);overflow:auto;padding:18px 18px 28px}
#status{font-weight:600;font-size:18px;line-height:1.3;margin:0 0 14px}
.busy::before{content:"";display:inline-block;width:.8em;height:.8em;margin-right:.5em;border:3px solid var(--line);border-top-color:var(--hot);border-radius:50%;animation:spin 1s linear infinite}
@keyframes spin{to{transform:rotate(1turn)}}
@media(prefers-reduced-motion:reduce){.busy::before{animation-duration:6s}}
fieldset{border:0;padding:0;margin:0 0 14px}
legend,.head{font-weight:600;padding:0;margin:0 0 4px}
.layer{display:flex;align-items:center;gap:10px;min-height:44px;border-bottom:1px solid var(--line);cursor:pointer}
.layer input{appearance:none;width:22px;height:22px;margin:0;border:2px solid var(--c);border-radius:5px;flex:none;cursor:pointer}
.layer input:checked{background:var(--c);box-shadow:inset 0 0 0 3px var(--panel)}
.layer b{margin-left:auto;font-variant-numeric:tabular-nums}
.range{display:grid;grid-template-columns:1fr auto;margin-bottom:10px}
.range input{grid-column:1/-1;width:100%;height:32px;accent-color:var(--cover)}
.note{font-size:14px;color:var(--soft);margin:0 0 8px}
a{color:inherit}
@container(max-width:760px){.cropping #cropPanel{display:grid;grid-template-columns:1fr 136px;gap:8px}#cropPanel>*{margin:0}#cropPanel>:nth-child(n+3){grid-column:1/-1}#app{grid-template:auto minmax(0,1fr) auto/minmax(0,1fr)}main{padding:10px}aside{padding:14px 16px;max-height:46cqh;border-top:1px solid var(--line)}header{padding-block:8px;gap:8px 12px}#status{font-size:16px;margin-bottom:10px}.selected #adding,.selected #saved,.selected #views{display:none}}
`;

export const MARKUP = `
<div id="app">
<header id="bar"><slot></slot>
<label class="file" id="open">Open images or a PDF<input id="file" type="file" accept="image/*,application/pdf,.pdf" multiple></label>
<slot name="after"></slot>
<select id="pdfPage" aria-label="Page" hidden></select>
<div id="finish" hidden><button type="button" id="cancel">Cancel</button><button type="button" id="done" disabled>Use these notes</button></div>
</header>
<main id="main"><div id="sheet"><img id="image" alt="Page of sheet music"><svg id="overlay" role="img" aria-label="Recognized symbols"></svg></div><div id="engraved" hidden></div><div id="photoSheet"><canvas></canvas><svg id="corners" role="group" aria-label="Corners of the page"></svg></div></main>
<aside>
<div id="cropPanel"><p class="what"><strong>Corners of the page</strong>Drag them, or move them with the arrow keys.</p>
<canvas id="loupe" width="480" height="300" aria-hidden="true"></canvas>
<div class="row"><button type="button" id="cropFound">Automatic</button><button type="button" id="cropWhole">Whole image</button></div>
<button type="button" id="cropSecond" class="wide"></button>
<div class="row"><button type="button" id="cropCancel">Cancel</button><button type="button" id="cropDone" class="main">Read the page</button></div></div>
<p id="status" role="status">Loading…</p>
<fieldset class="tabs" id="views" aria-label="View"><label><input type="radio" name="view" value="image">Original</label><label><input type="radio" name="view" value="both" checked>Both</label><label><input type="radio" name="view" value="notes">New notes</label><label><input type="radio" name="view" value="engraved">New layout</label></fieldset>
<label class="range" id="fade"><span>Original in the background</span><output id="photoOut"></output><input id="photo" type="range" min="0" max="100"></label>
<div id="tools">
<div id="history"><div class="row"><button type="button" id="undo">Undo</button><button type="button" id="redo">Redo</button><button type="button" id="reset">Undo all</button></div>
<p class="note" id="saved"></p></div>
<button type="button" id="problem" class="wide">Next measure that does not add up</button>
<label class="layer check"><input id="sure" type="checkbox">Color by confidence</label>
<div id="sureInfo" hidden><span id="scale"></span><p class="ends"><span>doubtful</span><span>sure</span></p>
<button type="button" id="doubtful" class="wide"></button></div>
<div id="adding"><fieldset class="tabs" id="toolList"><legend>Select or add</legend></fieldset>
<p class="note" id="toolHint"></p></div>
<canvas id="original" width="528" height="312" aria-label="The same place on your page" hidden></canvas>
<div id="info"></div>
</div>
<button type="button" id="download" class="wide main" disabled>Download MusicXML</button>
<button type="button" id="downloadAll" class="wide" hidden></button>
<div id="options">
<fieldset id="layers"><legend>Show on the page</legend></fieldset>
<label class="range" id="strength"><span>Strength of the colors</span><output id="alphaOut"></output><input id="alpha" type="range" min="0" max="100"></label>
</div>
<div class="row"><button type="button" id="crop">Crop the page</button><button type="button" id="turn">Turn the page</button></div>
<label class="range"><span>Size of the page</span><output id="zoomOut"></output><input id="zoom" type="range" min="50" max="400" step="10"></label>
<p class="note">Drag symbols to move them, in every view. Keys for the selected symbol: arrows up and down change the pitch, left and right go to the next one, 1, 2, 4, 8, 6 and 3 set the value from whole to thirty-second, a period adds a dot, Delete removes it. Enter in the text of a syllable goes on to the next one.</p>
<p class="note">Development version. On pages written by hand, lyrics, chord symbols and grace notes are not read yet.</p>
<p class="note">Works with rules and shapes, without machine learning. Engraved with <a href="https://www.verovio.org">Verovio</a> (LGPL). <a href="https://github.com/detlev-funke/segno">Source code</a></p>
</aside>
</div>
`;

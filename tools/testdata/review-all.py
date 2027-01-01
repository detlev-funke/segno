"""One file for reviewing all examples: every page with what is recognized on it at the moment, as the app shows it.

    python3 tools/testdata/review-all.py                 recognizes all pages and writes the next review file
    python3 tools/testdata/review-all.py of <folder>     the same for a collection of its own in that folder of the test data
    python3 tools/testdata/review-all.py accept <text>   takes over the text that was copied from a review file

Pages that were ticked without any mark are left out of the next file as long as their result stays the same. The folder
`review` of the private test data has the list of the pages, `pages.json`, and what is known about earlier reviews:
`checked.json`, and for each file `state-<n>.json.gz` with its results and `report-<n>.txt` with the answer.
A collection of its own has its folder `review` in its own folder, and its own numbers. The file itself goes to
`target/review`. It has everything in it and needs no connection.
"""
import base64, concurrent.futures, datetime, gzip, hashlib, html, io, json, pathlib, re, subprocess, sys
from PIL import Image

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
DATA = ROOT / "testdata/private"
OUT = ROOT / "target/review"
WIDTH = 1250
"""Pixels, unless the space between two staff lines would be smaller than this:"""
MIN_SPACING = 8.5
TEXTS = r"(?:<work>.*?</work>|<creator .*?</creator>|<rights>.*?</rights>|<credit .*?</credit>|<part-name>.*?</part-name>)\n?"
"""The side of its line on which a dot is written is a place as well:"""
PLACES = r'(?<=<dot) placement="\w+"'
KINDS = {"title": "Title", "subtitle": "Subtitle", "composer": "Music", "lyricist": "Words", "arranger": "Arranger", "rights": "Rights"}


def load(path, fallback):
    return json.loads(path.read_text()) if path.exists() else fallback


def save(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=1) + "\n")


def result(page):
    """What a person approves, without places, which can shift by a pixel."""
    short = lambda text: hashlib.sha256(text.encode()).hexdigest()[:12]
    texts = [[t["kind"], t["verse"], t["text"]] for t in page["texts"]]
    return {"music": short(re.sub(f"{TEXTS}|{PLACES}", "", page["musicxml"], flags=re.S)), "texts": short(json.dumps(texts))}


def folder(collection):
    """Where the list of the pages and the earlier reviews are."""
    return DATA / collection / "review"


def recognize(entries):
    """The current results by id. Pages are only read again if the program or the file has changed."""
    subprocess.run("cargo build -q --release -p omr-wasm --example review_pages".split(), cwd=ROOT, check=True)
    program = ROOT / "target/release/examples/review_pages"
    version = hashlib.sha256(program.read_bytes()).hexdigest()[:12]
    out = OUT / "pages"
    out.mkdir(parents=True, exist_ok=True)
    if load(out / "version.json", "") != version:
        for old in out.glob("*.json"):
            old.unlink()
        save(out / "version.json", version)
    path = lambda e: out / f"{e['id']}.json"
    is_new = lambda e: path(e).exists() and path(e).stat().st_mtime > (DATA / e["file"]).stat().st_mtime
    jobs = [[str(DATA / e["file"]), e["page"], str(out / e["id"])] for e in entries if not is_new(e)]
    save(OUT / "jobs.json", jobs)
    if jobs:
        subprocess.run([program, OUT / "jobs.json"], check=True)
    return {e["id"]: load(path(e), None) for e in entries}


def small(entry, page):
    """The image as text for the file, and its original size."""
    image = Image.open(OUT / "pages" / f"{entry['id']}.png").convert("L")
    spacing = min((s["s"] for s in page["staves"]), default=WIDTH)
    scale = min(1, max(WIDTH / image.width, MIN_SPACING / spacing))
    size = (round(image.width * scale), round(image.height * scale))
    file = io.BytesIO()
    image.resize(size, Image.LANCZOS).save(file, "WEBP", quality=42, method=6)
    return image.size, base64.b64encode(file.getvalue()).decode()


def described(page):
    """What the lines of text were taken for, which cannot be seen on the page."""
    parts = [f"<b>{name}</b> {html.escape(' / '.join(t['text'] for t in page['texts'] if t['kind'] == kind))}" for kind, name in KINDS.items() if any(t["kind"] == kind for t in page["texts"])]
    verses = sorted({t["verse"] or 0 for t in page["texts"] if t["kind"] == "verse"})
    if verses:
        parts.append(f"<b>More verses</b> {', '.join(str(v) if v else 'without number' for v in verses)}")
    return " ".join(f"<span>{p}</span>" for p in parts)


def section(entry, page, size, before):
    width, height = size
    now, off = result(page), len(page["measures"])
    facts = f"{len(page['notes'])} notes" + (f", {off} {'measure' if off == 1 else 'measures'} off" if off else "")
    changed = [name for name, key in {"notes": "music", "text": "texts"}.items() if before and before[key] != now[key]]
    again = f"<em>{' and '.join(changed)} changed since you checked it</em>" if changed else ""
    name = html.escape(entry["title"])
    return f"""<section id="{entry['id']}" data-title="{name}"><div class="bar"><h2>{name}</h2><span>{facts} {again}</span><label class="check"><input type="checkbox"> Checked</label></div>
<p class="texts">{described(page)}</p>
<div class="page" style="aspect-ratio:{width}/{height}"><img alt="{name}"><svg viewBox="0 0 {width} {height}"><g class="notation"></g><g class="marks"></g></svg></div></section>"""


def build(collection=""):
    own = folder(collection)
    entries = load(own / "pages.json", None)
    checked = load(own / "checked.json", {})
    number = 1 + max((int(p.name.split("-")[1].split(".")[0]) for p in own.glob("state-*.json.gz")), default=0)
    pages = recognize(entries)
    left = [e for e in entries if checked.get(e["id"]) != result(pages[e["id"]])]
    files = [OUT / "pages" / f"{e['id']}.json" for e in left]
    drawn = subprocess.run(["node", HERE / "review-all.mjs", *files], check=True, capture_output=True, text=True).stdout.split("\n")
    with concurrent.futures.ThreadPoolExecutor(3) as pool:
        images = list(pool.map(lambda e: small(e, pages[e["id"]]), left))
    data = []
    for e, svg, (_, image) in zip(left, drawn, images):
        packed = base64.b64encode(gzip.compress(svg.encode(), 9, mtime=0)).decode()
        data.append(f'<script type="text/plain" data-image="{e["id"]}">{image}</script><script type="text/plain" data-svg="{e["id"]}">{packed}</script>')
    sections = [section(e, pages[e["id"]], size, checked.get(e["id"])) for e, (size, _) in zip(left, images)]
    read = lambda name: (HERE / name).read_text()
    parts = {"NUMBER": f"{collection} {number}".strip(), "DAY": datetime.date.today().isoformat(), "CSS": read("review-all.css"), "SCRIPT": read("review-all-page.js"), "SECTIONS": "\n".join(sections), "DATA": "\n".join(data)}
    page = read("review-all.html")
    for key, value in parts.items():
        page = page.replace("{{" + key + "}}", value)
    out = OUT / f"segno-review-{collection}{'-' if collection else ''}{number}.html"
    out.write_text(page)
    with gzip.open(own / f"state-{number}.json.gz", "wt") as file:
        json.dump({e["id"]: {"result": result(pages[e["id"]]), **pages[e["id"]]} for e in left}, file, ensure_ascii=False)
    print(f"{out}: {len(left)} of {len(entries)} pages, {len(page) / 1e6:.1f} MB")


def nearest(page, x, y):
    """The recognized symbols around a mark, the closest first."""
    found = []
    for layer, items in page.items():
        if isinstance(items, list):
            found += [(((i["x"] - x) ** 2 + (i["y"] - y) ** 2) ** 0.5, layer, i) for i in items if isinstance(i, dict) and "x" in i and "y" in i]
    about = lambda i: i.get("text") or i.get("mark") or i.get("kind") or i.get("value") or ""
    return ", ".join(f"{layer[:-1]} {about(i)} ({i['x']:.0f},{i['y']:.0f})" for _, layer, i in sorted(found, key=lambda f: f[0])[:3])


def accept(path):
    report = pathlib.Path(path).read_text()
    collection, number = re.search(r"segno review (?:(\S+) )?(\d+)$", report, re.M).groups()
    own = folder(collection or "")
    ticked = re.search(r"^Checked \(.*?\): *(.*)$", report, re.M).group(1)
    marks, page = {}, None
    for line in report.split("\n"):
        place = re.match(r"\s+\d+\. (\d+),(\d+)", line)
        if place:
            marks[page].append(tuple(map(int, place.groups())))
        elif line and not line.startswith(("segno review", "Checked (")):
            page = line.split(" ")[0]
            marks[page] = []
    with gzip.open(own / f"state-{number}.json.gz", "rt") as file:
        state = json.load(file)
    checked = load(own / "checked.json", {})
    done = [i for i in ticked.split(", ") if i in state and not marks.get(i)]
    checked.update({i: state[i]["result"] for i in done})
    save(own / "checked.json", checked)
    (own / f"report-{number}.txt").write_text(report.strip() + "\n")
    print(f"{len(done)} pages are checked now, {len(checked)} in all.")
    for page, places in marks.items():
        for x, y in places:
            print(f"{page} {x},{y}: {nearest(state[page], x, y)}")


if sys.argv[1:2] == ["accept"]:
    accept(sys.argv[2])
elif sys.argv[1:2] == ["of"]:
    build(sys.argv[2])
else:
    build()

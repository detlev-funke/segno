"""Maps every note of the ground truth to its place on the photo.

The height follows from staff lines and pitch, only the x position is searched: by dynamic
programming over the onsets of each measure, anchored at the barlines.
Usage: align.py <output dir of segno> <staves.json> <onsets.json> <output.json>
"""
import json
import sys

import numpy as np
from PIL import Image

STEPS = "CDEFGAB"
# Diatonic step of the middle line for each clef
MIDDLE = {"G": 4 * 7 + 6, "F": 3 * 7 + 1, "C": 4 * 7 + 0}


CUE = 0.75  # Size of cue noteheads compared to normal ones


class Staff:
    def __init__(self, data):
        self.x0, self.x1 = data["x0"], data["x1"]
        self.lines = [np.array(line) for line in data["lines"]]

    def line(self, k, x):
        return np.interp(x, self.lines[k][:, 0], self.lines[k][:, 1])

    def spacing(self, x):
        return (self.line(4, x) - self.line(0, x)) / 4

    def y(self, half_steps_up, x):
        """Height in half staff spacings above the middle line."""
        return self.line(2, x) - half_steps_up * self.spacing(x) / 2


def head_score(ink, x, y, s, kind):
    """1 = perfect match. Compares the ink in a tilted ellipse with the kind of head and its surroundings."""
    r = int(np.ceil(s))
    yy, xx = np.mgrid[-r : r + 1, -r : r + 1]
    ix, iy = int(round(x - 0.5)), int(round(y - 0.5))
    if ix - r < 0 or iy - r < 0 or ix + r >= ink.shape[1] or iy + r >= ink.shape[0]:
        return 0.0
    patch = ink[iy - r : iy + r + 1, ix - r : ix + r + 1]
    a = np.radians(-22 if kind != "whole" else 0)
    u, v = xx * np.cos(a) + yy * np.sin(a), -xx * np.sin(a) + yy * np.cos(a)
    d = np.hypot(u / (0.66 * s), v / (0.46 * s))
    inside, core, rim = patch[d <= 0.9].mean(), patch[d <= 0.4].mean(), patch[(d > 0.6) & (d <= 1.0)].mean()
    # Next to the head there is nothing black but the stem.
    side = patch[(np.abs(xx) > 0.8 * s) & (np.abs(yy) < 0.35 * s)].mean()
    if kind == "filled":
        return inside - 0.5 * side
    return rim + 0.6 * (1 - core) - 0.3 - 0.5 * side


def rest_score(ink, x, staff, s):
    r = int(0.5 * s)
    ix = int(x)
    top, bottom = int(staff.line(1, x)), int(staff.line(3, x))
    patch = ink[top : bottom + 1, max(ix - r, 0) : ix + r + 1]
    return min(1.0, 2.0 * patch.mean())


def barlines(ink, top, bottom):
    """Columns that are black without a gap from the top line to the bottom line of the system."""
    x0, x1 = int(max(top.x0, bottom.x0)), int(min(top.x1, bottom.x1))
    s = top.spacing((x0 + x1) / 2)
    full = []
    for x in range(x0, x1 + 1):
        ys = np.arange(int(top.line(0, x)), int(bottom.line(4, x)))
        # Slightly slanted strokes: the best of three neighboring columns per row
        cols = ink[ys, max(x - 1, 0) : x + 2].any(axis=1)
        if cols.mean() > 0.93:
            full.append(x)
    groups = []
    for x in full:
        if groups and x - groups[-1][-1] <= 1.2 * s:
            groups[-1].append(x)
        else:
            groups.append([x])
    return [(g[0] + g[-1]) / 2 + 0.5 for g in groups]


def near(ink, staff, x, reach):
    """The darkest column close to a barline that is roughly known."""
    def dark(c):
        ys = np.arange(int(staff.line(0, c)), int(staff.line(4, c)) + 1)
        c = min(max(int(c), 1), ink.shape[1] - 2)
        return ink[ys, c - 1 : c + 2].any(axis=1).mean()

    xs = np.arange(x - reach, x + reach + 1)
    score = np.array([dark(c) for c in xs]) - 0.1 * np.abs(xs - x) / reach
    best = xs[score > score.max() - 0.02]
    return float(best.mean()) + 0.5


def main(folder, lines, notes, out):
    data = json.load(open(lines))["staves"]
    spacing = Staff(data[0]).spacing(data[0]["x0"])
    # Heads of small photos are only a few pixels wide, so they are compared in an enlarged image.
    zoom = 1 if spacing > 10 else int(np.ceil(12 / spacing))
    if zoom == 1:
        ink = np.array(Image.open(f"{folder}/1-binary.png").convert("L")) < 128
    else:
        level = Image.open(f"{folder}/1-level.png").convert("L")
        ink = np.array(level.resize((level.width * zoom, level.height * zoom), Image.BICUBIC)) < 128
        for s in data:
            s["x0"], s["x1"] = s["x0"] * zoom, s["x1"] * zoom
            s["lines"] = [[[x * zoom, y * zoom] for x, y in line] for line in s["lines"]]
    staves = [Staff(s) for s in data]
    truth = json.load(open(notes))
    clefs = truth["clefs"]
    heads, bars, accidentals, dynamics, rests, warnings = [], [], [], [], [], []
    for si, system in enumerate(truth["systems"]):
        group = staves[si * len(clefs) : (si + 1) * len(clefs)]
        hints = system.get("bars")
        if hints:
            found = [near(ink, group[0], x * zoom, 0.8 * group[0].spacing(x * zoom)) for x in hints]
        else:
            found = barlines(ink, group[0], group[-1])
        repeat = system["measures"][0]["start"]
        need = len(system["measures"]) + 1 + repeat
        if len(found) != need:
            warnings.append(f"System {si + 1}: found {len(found)} barlines, expected {need}")
            continue
        for i, signs in enumerate(truth["key"] if si == 0 or not truth["keyOnce"] else []):
            # Only roughly to the right of the key signature.
            x = found[0] + 9 * group[i].spacing(found[0])
            for sign in signs:
                accidentals.append({"staff": si * len(clefs) + i, "step": sign["step"], "kind": sign["kind"], "x": round(x, 1), "y": round(float(group[i].y(sign["step"], x)), 1)})
        if repeat:
            found.pop(0)
        for mi, measure in enumerate(system["measures"]):
            left, right = found[mi], found[mi + 1]
            bars.append({"measure": measure["name"], "system": si, "x0": left, "x1": right, "bar": measure["bar"]})
            if mi == 0 and repeat:
                bars[-1]["start"] = left
            first = len(heads)
            align_measure(ink, group, clefs, measure, [x * zoom for x in measure.get("rests") or []], left, right, si * len(clefs), heads, accidentals, dynamics, rests, warnings)
            for h in heads[first:]:
                h["order"] = (len(bars), h["t"])
    curves = connect(heads)
    if zoom > 1:
        for item in heads + bars + accidentals + dynamics + rests:
            for k in {"x", "y", "s", "x0", "x1", "start"} & item.keys():
                item[k] = round(item[k] / zoom, 2)
    json.dump({"signature": truth["signature"], "heads": heads, "curves": curves, "measures": bars, "accidentals": accidentals, "dynamics": dynamics, "rests": rests, "warnings": warnings}, open(out, "w"), indent=1)
    scores = [h["score"] for h in heads]
    print(f"{len(curves)} ties and slurs")
    print(f"{len(heads)} noteheads mapped, weakest match {min(scores):.2f}, mean {np.mean(scores):.2f}")
    for w in warnings:
        print("WARNING", w)


def connect(heads):
    """Ties and slurs with the indices of the heads they connect. The side of a tie is not part of the transcription."""
    order = sorted(range(len(heads)), key=lambda i: heads[i]["order"])
    curves, open_slurs, open_ties = [], {}, {}
    for i in order:
        h = heads[i]
        slurs, tie, tie_stop = h.pop("marks")
        h.pop("order")
        pitch = (h["staff"], h["voice"], h["step"])
        if tie_stop:
            curves.append({"kind": "tie", "from": open_ties.pop(pitch), "to": i, "above": None})
        if tie:
            open_ties[pitch] = i
        for s in sorted(slurs, key=lambda s: s["start"]):
            key = (h["staff"], s["label"])
            if s["start"]:
                open_slurs[key] = i
            else:
                curves.append({"kind": "slur", "from": open_slurs.pop(key), "to": i, "above": int(s["label"]) % 2 == 1})
    return curves


def align_measure(ink, group, clefs, measure, known, left, right, first_staff, heads, accidentals, dynamics, rests, warnings):
    s = group[0].spacing((left + right) / 2)
    xs = np.arange(left + 1.0 * s, right - 0.6 * s, 1.0)
    onsets = measure["onsets"]
    tables, details = [], []
    for onset in onsets:
        total, parts = np.zeros(len(xs)), []
        for item in onset["items"]:
            staff = group[item["staff"] - 1]
            if not item["pitches"]:
                if known:
                    sc = np.where(np.abs(xs - known.pop(0)) <= 0.5, 1.0, -9.0)
                else:
                    sc = np.array([rest_score(ink, x, staff, s) for x in xs])
                total += sc
                continue
            for p in item["pitches"]:
                up = STEPS.index(p["step"]) + 7 * p["octave"] - MIDDLE[clefs[item["staff"] - 1]]
                size = s * (CUE if item["cue"] else 1.0)
                sc = np.array([head_score(ink, x, staff.y(up, x), size, item["kind"]) for x in xs])
                # Heads of a chord or of two voices may be offset from each other.
                limit = int(1.9 * s) if (p["displaced"] or item["secondary"]) else int(0.35 * s)
                best, arg = sc.copy(), np.arange(len(xs))
                for dx in range(-int(0.35 * s), limit + 1):
                    shifted = np.full(len(xs), -1.0)
                    src = np.arange(len(xs)) + dx
                    ok = (src >= 0) & (src < len(xs))
                    shifted[ok] = sc[src[ok]] - 0.02 * abs(dx) / s
                    better = shifted > best
                    best[better], arg[better] = shifted[better], src[better]
                total += best
                parts.append((onset["t"], item, p, up, staff, sc, arg))
        tables.append(total / len(onset["items"]))
        details.append(parts)
    # Next to a rest there is more space than between two notes, so that no stem is taken for one.
    resting = [all(not item["pitches"] for item in onset["items"]) for onset in onsets]
    gaps = [int((1.8 if a or b else 1.2) * s) for a, b in zip(resting, resting[1:])]
    cost = tables[0].copy()
    back = []
    for t, gap in zip(tables[1:], gaps):
        reach = np.maximum.accumulate(cost)
        prev = np.concatenate([np.full(gap, -1e9), reach[:-gap]])
        where = np.zeros(len(xs), int)
        best_i = 0
        for i in range(len(xs)):
            j = i - gap
            if j >= 0 and cost[j] > cost[best_i]:
                best_i = j
            where[i] = best_i
        back.append(where)
        cost = prev + t
    i = int(np.argmax(cost))
    path = [i]
    for where in reversed(back):
        i = where[i]
        path.append(i)
    for onset, parts, i in zip(onsets, details, reversed(path)):
        for item in onset["items"]:
            if not item["pitches"]:
                # Rests of a second voice are not at the middle line, so the height is only rough.
                x = float(xs[i])
                y = float(group[item["staff"] - 1].y(0, x))
                rests.append({"staff": first_staff + item["staff"] - 1, "value": item["value"], "dots": item["dots"], "x": round(x, 1), "y": round(y, 1)})
        for t, item, p, up, staff, sc, arg in parts:
            x = float(xs[arg[i]])
            score = float(sc[arg[i]])
            heads.append({
                "measure": measure["name"], "t": t, "staff": item["staff"], "staffIndex": first_staff + item["staff"] - 1, "step": up, "voice": item["voice"], "kind": item["kind"], "value": item["value"], "dots": item["dots"], "triplet": item["triplet"],
                "name": p["name"], "x": round(x, 1), "y": round(float(staff.y(up, x)), 1), "s": round(float(s) * (CUE if item["cue"] else 1.0), 2),
                "score": round(score, 2),
                # Only until the ties and slurs are connected
                "marks": (item["slurs"] if p is item["pitches"][0] else [], p["tie"], p["tieStop"]),
            })
            if p.get("accidental"):
                # Position of the note; the sign itself is to the left of it.
                accidentals.append({"staff": first_staff + item["staff"] - 1, "step": up, "kind": p["accidental"], "x": round(x, 1), "y": round(float(staff.y(up, x)), 1)})
            if item.get("dynamic") and p is item["pitches"][0]:
                # Position of the note; the mark itself is somewhere above or below it.
                dynamics.append({"mark": item["dynamic"], "measure": measure["name"], "x": round(x, 1), "y": round(float(staff.y(up, x)), 1)})
            if score < 0.45:
                warnings.append(f"Measure {measure['name']}, {p['name']}: weak match {score:.2f} at x={x:.0f}")


main(*sys.argv[1:])

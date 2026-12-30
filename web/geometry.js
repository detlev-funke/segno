// Places on the page: heights of the staff lines, steps and names of pitches.

/** Height of a staff line (0 = top) at x, continued straight beyond its ends. */
export function lineY(staff, line, x) {
  const p = staff.lines[line];
  let i = p.findIndex((q) => q[0] >= x);
  i = i < 0 ? p.length - 1 : Math.max(1, i);
  const [[xa, ya], [xb, yb]] = [p[i - 1], p[i]];
  return ya + ((yb - ya) * (x - xa)) / (xb - xa);
}

export const centerY = (staff, x) => lineY(staff, 2, x);
export const spacingAt = (staff, x) => (lineY(staff, 4, x) - lineY(staff, 0, x)) / 4;
/** The lines of a staff that are printed. */
export const printed = (staff) => (staff.single ? [staff.lines[2]] : staff.lines);
/** Notes for clapping stay on their line. */
export const stepOn = (staff, step) => (staff.single ? 0 : step);
export const ends = (staff) => [staff.lines[2][0][0], staff.lines[2].at(-1)[0]];

/** Height of a step, counted in half staff spacings above the middle line. */
export const stepY = (staff, step, x) => centerY(staff, x) - (step * spacingAt(staff, x)) / 2;
export const stepAt = (staff, x, y) => Math.round((-2 * (y - centerY(staff, x))) / spacingAt(staff, x));

/** Index of the closest staff within `reach` staff spacings of its middle line, or -1. */
export function staffAt(page, x, y, reach) {
  let best = [reach, -1];
  page.staves.forEach((staff, i) => {
    const [x0, x1] = ends(staff);
    const s = spacingAt(staff, x);
    const d = (Math.abs(y - centerY(staff, x)) + Math.max(x0 - x, x - x1, 0)) / s;
    if (d < best[0]) best = [d, i];
  });
  return best[1];
}

/** Point on the middle line, which tells the recognition which staff is meant. */
export const on = (page, staff, x) => [x, centerY(page.staves[staff], x)];

/** Letter, line and octave of a clef like "G2", or "G2-1" for a small 8 below it */
export const partsOf = (clef) => [clef[0], Number(clef[1]), Number(clef.slice(2) || 0)];
const CLEF_MIDDLE = { G: 32, F: 24, C: 28, P: 30 };
/** The clef that is valid at a place in a staff. */
export const clefAt = (staff, x) => staff.changes.filter((c) => c.x < x).at(-1)?.clef ?? staff.clef;
/** Diatonic number (7 * octave + step from C) of a step on a staff. */
export const pitchAt = (staff, step, x) => {
  const [letter, line, octave] = partsOf(clefAt(staff, x));
  return CLEF_MIDDLE[letter] - 2 * (line - 3) + 7 * octave + step;
};
export const pitchName = (pitch, alter = 0) => `${'CDEFGAB'[((pitch % 7) + 7) % 7]}${{ '-1': '♭', 1: '♯' }[alter] ?? ''}${Math.floor(pitch / 7)}`;
/** What a note at a place of a staff is called. */
export const nameAt = (staff, step, x) => (staff.single ? '' : pitchName(pitchAt(staff, step, x)));

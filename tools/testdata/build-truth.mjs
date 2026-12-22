// Builds all derived files and the review page from testdata/private/<name>/truth.txt.
// Usage: node build-truth.mjs <name>
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseTruth, toMusicXml, toOnsets, validate } from './truth.mjs';
import { reviewPage } from './review.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '../..');
const dir = join(root, 'testdata/private', process.argv[2]);
const work = join(dir, 'build');
mkdirSync(work, { recursive: true });
const run = (cmd, args) => process.stdout.write(execFileSync(cmd, args, { cwd: root, encoding: 'utf8' }));

const score = parseTruth(readFileSync(join(dir, 'truth.txt'), 'utf8'));
const problems = validate(score);
problems.forEach((p) => console.log('PROBLEM', p));
if (problems.length) process.exit(1);
writeFileSync(join(dir, 'truth.musicxml'), toMusicXml(score));
writeFileSync(join(work, 'onsets.json'), JSON.stringify(toOnsets(score)));
run('cargo', ['run', '--release', '-q', '--bin', 'segno', '--', join(dir, 'page.jpg'), work]);
// Verified lines take precedence over what the current code detects.
const verified = join(dir, 'staves.json');
const lines = existsSync(verified) ? verified : join(work, 'staves.json');
run('python3', ['tools/testdata/align.py', join(work, '1-binary.png'), lines, join(work, 'onsets.json'), join(dir, 'positions.json')]);
const html = await reviewPage(score, {
  photo: readFileSync(join(dir, 'page.jpg')),
  staves: JSON.parse(readFileSync(lines, 'utf8')).staves,
  positions: JSON.parse(readFileSync(join(dir, 'positions.json'), 'utf8')),
});
writeFileSync(join(dir, 'review.html'), html);
console.log('Review page:', join(dir, 'review.html'));

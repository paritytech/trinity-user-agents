// Checks cotton-candy-avatar.mjs against vectors.txt:  node docs/design/cotton-candy-avatar/check-vectors.mjs
// With --write it rewrites the expected outputs for the same inputs instead, for a new VERSION.
import { readFileSync, writeFileSync } from 'node:fs';
import { avatarSpec, seedOf, rng, VERSION } from './cotton-candy-avatar.mjs';

const file = new URL('./vectors.txt', import.meta.url);
const SPLIT = { 'even': 'even', 'main colour larger': 'main', 'second colour larger': 'second' };
const [header, ...lines] = readFileSync(file, 'utf8').split('\n').filter(Boolean);
const expected = input => {
  const bytes = input === '-' ? [] : input.match(/../g).map(b => parseInt(b, 16));
  const seed = seedOf(bytes), r = rng(seed), s = avatarSpec(seed);
  return [input, seed, ...[r(), r(), r()].map(v => Math.round(v * 4294967296)), s.family, SPLIT[s.split], s.cloud, s.ground, s.lighter ? 1 : 0, ...s.hues,
    ...['one', 'two', 'pale1', 'pale2', 'edge', 'ink', 'inkShadow'].map(k => s.colors[k]), ...s.axis, ...s.clouds.flat()].join(' ');
};
if (process.argv.includes('--write')) {
  writeFileSync(file, [header.replace(/v\d+/, `v${VERSION}`), ...lines.map(l => expected(l.split(' ')[0]))].join('\n') + '\n');
  console.log(`cotton candy vectors: ${lines.length} written for v${VERSION}`);
  process.exit(0);
}
const failures = lines.filter(l => expected(l.split(' ')[0]) !== l);
console.log(`cotton candy vectors: ${lines.length} checked, ${failures.length} failures`);
failures.slice(0, 5).forEach(l => console.log(`  want ${l}\n  got  ${expected(l.split(' ')[0])}`));
process.exit(lines.length >= 1000 && !failures.length ? 0 : 1);

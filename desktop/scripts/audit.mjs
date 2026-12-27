import { readFileSync } from 'node:fs';

const events = JSON.parse(readFileSync(process.argv[2], 'utf8'));
if (!Array.isArray(events)) throw new TypeError('需要 JSON 数组');

for (let i = 1; i < events.length; i++) {
  const prev = events[i - 1];
  const current = events[i];
  const expected = prev.seq + 1;
  const hasHash = typeof prev.hash === 'string' && prev.hash.length > 0;
  if (current.seq !== expected || !hasHash || current.prev_hash !== prev.hash) {
    console.log('缺口', expected);
    process.exit(1);
  }
}
console.log('连续', events.length);

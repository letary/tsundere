// The judge of the differential test's divergences (`tests/differential.rs`, `DIFF_OUT`): runs
// each pattern on its subject in node and says which engine V8 agrees with.
//
//   node crates/regexp/gen/judge.mjs <divergences.jsonl>
//
// Prints a count per verdict and the cases where V8 agrees with regress or with neither (those
// are this engine's to explain); V8 itself departs from the spec in places, so a verdict is a
// lead, not a proof.

import { readFileSync } from "node:fs";

const file = process.argv[2];
if (!file) throw new Error("usage: node judge.mjs <divergences.jsonl>");
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const verdicts = new Map();
const kept = [];
for (const line of readFileSync(file, "utf8").split("\n")) {
  if (!line.trim()) continue;
  const d = JSON.parse(line);
  const subject = String.fromCharCode(...d.subject);
  let v8;
  try {
    const re = new RegExp(d.pattern, d.flags + "d");
    const m = re.exec(subject);
    v8 = m === null ? null : Array.from(m.indices, (x) => (x === undefined ? null : x));
  } catch {
    v8 = "Err";
  }
  const verdict = same(v8, d.ours) ? "v8 = ours" : same(v8, d.regress) ? "v8 = regress" : "v8 = neither";
  verdicts.set(verdict, (verdicts.get(verdict) ?? 0) + 1);
  if (verdict !== "v8 = ours") kept.push({ verdict, ...d, v8 });
}
for (const [v, n] of verdicts) console.log(`${v}: ${n}`);
for (const k of kept.slice(0, 60)) console.log(JSON.stringify(k));

// Whether two test262 result files (`bun tests/test262.ts ... --out <file>`) agree test for test:
//
//   bun tests/test262-diff.ts <baseline> <after> [--changed <file>]
//
// It prints the outcomes of `after`, then how many tests changed their outcome (the first 20 of
// them), how many are in one file only, and how many kept their outcome with another message (a
// changed error text: reported, not a failure). `--changed` writes the paths of the tests whose
// outcome changed, a line each (what `bun tests/test262.ts --only` takes). It exits with 1 when an
// outcome changed or a test is in one file only, else with 0.

import { readFileSync, writeFileSync } from "node:fs";

const args = process.argv.slice(2);
const at = args.indexOf("--changed");
const changedPath = at >= 0 ? args[at + 1] : undefined;
const [basePath, afterPath] = args.filter((_, i) => at < 0 || (i !== at && i !== at + 1));
if (!basePath || !afterPath) {
  console.error("usage: bun tests/test262-diff.ts <baseline> <after> [--changed <file>]");
  process.exit(2);
}

/** path -> [outcome, message], from the `<outcome>\t<path>\t<message>` lines of a result file. */
function load(path: string): Map<string, [string, string]> {
  const out = new Map<string, [string, string]>();
  for (const line of readFileSync(path, "utf8").split("\n")) {
    const parts = line.replace(/\r$/, "").split("\t");
    if (parts.length >= 2) out.set(parts[1], [parts[0], parts[2] ?? ""]);
  }
  return out;
}

const a = load(basePath);
const b = load(afterPath);
const moved: [string, string, string][] = [];
let messages = 0;
for (const [path, [outcome, message]] of a) {
  const after = b.get(path);
  if (!after) continue;
  if (after[0] !== outcome) moved.push([path, outcome, after[0]]);
  else if (after[1] !== message) messages++;
}
const missing = [...a.keys()].filter((p) => !b.has(p)).length + [...b.keys()].filter((p) => !a.has(p)).length;

const counts = new Map<string, number>();
for (const [outcome] of b.values()) counts.set(outcome, (counts.get(outcome) ?? 0) + 1);
console.log(`outcomes: ${[...counts].map(([k, n]) => `${k} ${n}`).join(", ")}`);
console.log(`tests ${b.size}, outcome changed ${moved.length}, only in one file ${missing}, same outcome with another message ${messages}`);
for (const [path, x, y] of moved.slice(0, 20)) console.log(`  ${path}: ${x} -> ${y}`);
if (changedPath) writeFileSync(changedPath, moved.map(([path]) => path + "\n").join(""));
process.exit(moved.length || missing ? 1 : 0);

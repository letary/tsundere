// The benchmark runner: `bun bench/run.ts [filter] [--runs N]`. The published comparison (V8
// with its JIT, native code, the host calls, start-up) is bench/compare.ts.
//
// Every engine runs the same program text: bench/<name>.js + bench/driver.js, which calls
// `main()` between two `now()` readings and prints the checksum and the milliseconds. The JS
// engines that lack `now` / `print` get a one-line prelude. A cell is the minimum over the runs;
// the checksum must agree across engines.
//
// Engines:
//   tsun        target/release/tsun-dev.exe (this project)
//   tsun-typed  target/release/tsun-dev.exe on bench/typed/<name>.ts: the same program with
//              declared f64 / i32 types (docs/language.md, "Declared types"); only the programs that have one
//   tsun-jit    target/jit/release/tsun-dev.exe (--features dere) on the same typed programs
//   tsun-loop   target/loop/release/tsun-dev.exe (--features loop-dispatch, if built)
//   tsun-noic   target/noic/release/tsun-dev.exe (--features no-ic, if built)
//   qjs        bench/engines/qjs.exe: the QuickJS the LeCodes desktop host links (bench/build-qjs.sh)
//   hermes     bench/engines/hermes.exe -O: the Hermes React Native ships (bench/build-hermes.sh)
//   v8-nojit   node --jitless
//   jsc-nojit  bun with BUN_JSC_useJIT=0
//
// An engine whose binary is missing is skipped.

import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";

const root = resolve(import.meta.dir, "..");
const bench = join(root, "bench");
// A directory of this checkout's own: two checkouts (a worktree next to the main one) run at once.
const tmp = join(tmpdir(), "tsun-bench-" + Bun.hash(root).toString(36));
mkdirSync(tmp, { recursive: true });

const args = process.argv.slice(2);
const runsAt = args.indexOf("--runs");
const runs = runsAt >= 0 ? Number(args[runsAt + 1]) : 5;
const filter = args.find((a, i) => !a.startsWith("--") && (runsAt < 0 || i !== runsAt + 1));

const PRELUDE = "const now = () => performance.now(); const print = console.log;\n";
// Hermes's command line has `print` but no `performance`: its clock is `Date.now()`, whole milliseconds.
const HERMES_PRELUDE = "const now = () => Date.now();\n";

type Engine = {
  name: string;
  exe: string;
  args: (file: string) => string[];
  // Put before the program: what the engine lacks of `now` / `print`.
  prelude?: string;
  env?: Record<string, string>;
  // The program's source file; none: the engine skips the program. Default bench/<name>.js.
  source?: (name: string) => string | undefined;
};

const typedSource = (name: string) => {
  const f = join(bench, "typed", name + ".ts");
  return existsSync(f) ? f : undefined;
};

const engines: Engine[] = [
  { name: "tsun", exe: join(root, "target/release/tsun-dev.exe"), args: (f) => ["run", f] },
  { name: "tsun-typed", exe: join(root, "target/release/tsun-dev.exe"), args: (f) => ["run", f], source: typedSource },
  { name: "tsun-jit", exe: join(root, "target/jit/release/tsun-dev.exe"), args: (f) => ["run", f], source: typedSource },
  { name: "tsun-loop", exe: join(root, "target/loop/release/tsun-dev.exe"), args: (f) => ["run", f] },
  { name: "tsun-noic", exe: join(root, "target/noic/release/tsun-dev.exe"), args: (f) => ["run", f] },
  { name: "qjs", exe: join(bench, "engines/qjs.exe"), args: (f) => [f] },
  { name: "hermes", exe: join(bench, "engines/hermes.exe"), args: (f) => ["-O", "-w", f], prelude: HERMES_PRELUDE },
  { name: "v8-nojit", exe: "node", args: (f) => ["--jitless", f], prelude: PRELUDE },
  { name: "jsc-nojit", exe: "bun", args: (f) => [f], prelude: PRELUDE, env: { BUN_JSC_useJIT: "0" } },
].filter((e) => !e.exe.includes(root) || existsSync(e.exe));

const driver = readFileSync(join(bench, "driver.js"), "utf8");
const programs = readdirSync(bench)
  .filter((f) => f.endsWith(".js") && f !== "driver.js")
  .map((f) => f.slice(0, -3))
  .filter((n) => !filter || n.includes(filter))
  .sort();

type Cell = { ms: number; sum: number } | { error: string };

function run(e: Engine, name: string, src: string): Cell {
  const source = readFileSync(src, "utf8") + "\n" + driver;
  const file = join(tmp, `${name}.${e.name}${src.endsWith(".ts") ? ".ts" : ".js"}`);
  writeFileSync(file, (e.prelude ?? "") + source);
  let best = Infinity;
  let sum = NaN;
  for (let i = 0; i < runs; i++) {
    const r = spawnSync(e.exe, e.args(file), { encoding: "utf8", env: { ...process.env, ...e.env } });
    const lines = (r.stdout ?? "").trim().split(/\r?\n/);
    if (r.status !== 0 || lines.length < 2) {
      return { error: (r.stderr ?? "").trim().split(/\r?\n/)[0] || `exit ${r.status}` };
    }
    sum = Number(lines[lines.length - 2]);
    best = Math.min(best, Number(lines[lines.length - 1]));
  }
  return { ms: best, sum };
}

const table: Record<string, Record<string, Cell>> = {};
for (const p of programs) {
  table[p] = {};
  for (const e of engines) {
    const src = e.source ? e.source(p) : join(bench, p + ".js");
    if (src) table[p][e.name] = run(e, p, src);
  }
}

const pad = (s: string, n: number) => s.padStart(n);
const width = 11;
console.log(pad("", 12) + engines.map((e) => pad(e.name, width)).join(""));
for (const p of programs) {
  const row = table[p];
  console.log(
    p.padEnd(12) +
      engines.map((e) => {
        const c = row[e.name];
        return pad(!c ? "-" : "error" in c ? "ERR" : c.ms.toFixed(1), width);
      }).join(""),
  );
}

console.log("\nspeed relative to qjs (higher is faster):");
console.log(pad("", 12) + engines.map((e) => pad(e.name, width)).join(""));
for (const p of programs) {
  const row = table[p];
  const base = row["qjs"];
  console.log(
    p.padEnd(12) +
      engines.map((e) => {
        const c = row[e.name];
        if (!base || !c || "error" in base || "error" in c) return pad("-", width);
        return pad((base.ms / c.ms).toFixed(2) + "x", width);
      }).join(""),
  );
}

let bad = false;
for (const p of programs) {
  const cells = Object.entries(table[p]);
  for (const [name, c] of cells) {
    if ("error" in c) {
      console.log(`\n${p} / ${name}: ${c.error}`);
      bad = true;
    }
  }
  const sums = cells.filter(([, c]) => !("error" in c)).map(([n, c]) => [n, (c as { sum: number }).sum] as const);
  const ref = sums[0]?.[1];
  for (const [name, sum] of sums) {
    if (!(Math.abs(sum - ref) <= 1e-9 * Math.max(1, Math.abs(ref)))) {
      console.log(`\nCHECKSUM MISMATCH in ${p}: ${name} = ${sum}, ${sums[0][0]} = ${ref}`);
      bad = true;
    }
  }
}
process.exit(bad ? 1 : 0);

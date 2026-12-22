// The full comparison of docs/benchmarks.md: `bun bench/compare.ts [filter] [--rounds N]
// [--save file.json] [--load file.json]`. Prints the markdown tables.
//
// Every program runs on every engine once per round, all engines in each round (N rounds, 7 by
// default); a cell is the best of the rounds, and the medians are tables of their own. As in
// bench/run.ts, the time is taken inside the program (bench/driver.js calls `main()` between two
// `now()` readings), so it leaves out the process's start-up and, for tsundere, compiling the
// source and the JIT's compile of the functions made before `main` runs; the start-up table times
// an empty program's whole process, and the last table what each run spent outside `main` (its
// wall time less the timed part).
//
// Engines, with their tables' heads (a program an engine has no source for is skipped; a missing
// binary skips the engine):
//   tsun            `tsun .js`: target/release/tsun-dev.exe (the interpreter) on bench/<name>.js
//   tsun-jit        `tsun-jit .js`: target/jit/release/tsun-dev.exe (--features dere) on the same
//   tsun-typed      `tsun .ts`: target/release/tsun-dev.exe on bench/typed/<name>.ts
//   tsun-typed-jit  `tsun-jit .ts`: target/jit/release/tsun-dev.exe on bench/typed/<name>.ts
//   qjs             bench/engines/qjs.exe (bench/build-qjs.sh) on the plain program
//   hermes          bench/engines/hermes.exe -O (bench/build-hermes.sh) on the plain program
//   v8-jitless      node --jitless on the plain program
//   v8              node on the plain program
//   native          target/native/release/bench-native.exe <name> (bench/native, Rust)
//
// The host-call programs (bench/hostcalls) call the host's `set4` and `getMatrix` 10,000,000 times;
// their table is in ns per iteration (the loop included: its own row is the loop with no call).
// tsundere runs them with `TSUN_HOST=bench`, node with the addon bench/engines/hostcalls.node
// (bench/build-napi.sh) as `api`; qjs.exe defines `api` itself.
//
// Checksums: every engine's checksum of a program must equal the others' within 1e-9 relative;
// a row that differs is marked and the exit status is 1.

import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";

const root = resolve(import.meta.dir, "..");
const bench = join(root, "bench");
const tmp = join(tmpdir(), "tsun-compare-" + Bun.hash(root).toString(36));
mkdirSync(tmp, { recursive: true });

const args = process.argv.slice(2);
const opt = (name: string) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : undefined;
};
const rounds = Number(opt("--rounds") ?? 7);
const save = opt("--save");
const load = opt("--load");
const filter = args.find((a, i) => !a.startsWith("--") && !["--rounds", "--save", "--load"].includes(args[i - 1]));

const HOST_CALLS = 10_000_000;
const PRELUDE = "const now = () => performance.now(); const print = console.log;\n";
// Hermes's command line has `print` but no `performance`: its clock is `Date.now()`, whole milliseconds.
const HERMES_PRELUDE = "const now = () => Date.now();\n";
const addon = join(bench, "engines/hostcalls.node").replaceAll("\\", "/");
const NODE_HOST = `globalThis.api = require(${JSON.stringify(addon)});\n`;

type Program = {
  name: string;
  // Which table: the programs, the host calls, or start-up.
  table: "programs" | "host" | "startup";
  plain?: string;
  typed?: string;
  native?: string;
};

type Engine = {
  name: string;
  // The column's head: which build, and which source it runs.
  label?: string;
  exe: string;
  args: (file: string) => string[];
  source: (p: Program) => string | undefined;
  // Put before the program: what the engine lacks of `now` / `print`.
  prelude?: string;
  // node: the host calls' `api` is the addon.
  nodeHost?: boolean;
  native?: boolean;
};

const tsunInterp = join(root, "target/release/tsun-dev.exe");
const tsunJit = join(root, "target/jit/release/tsun-dev.exe");
const nativeExe = join(root, "target/native/release/bench-native.exe");
const hermesExe = join(bench, "engines/hermes.exe");
const engines: Engine[] = [
  { name: "tsun", label: "tsun .js", exe: tsunInterp, args: (f) => ["run", f], source: (p) => p.plain },
  { name: "tsun-jit", label: "tsun-jit .js", exe: tsunJit, args: (f) => ["run", f], source: (p) => p.plain },
  { name: "tsun-typed", label: "tsun .ts", exe: tsunInterp, args: (f) => ["run", f], source: (p) => p.typed },
  { name: "tsun-typed-jit", label: "tsun-jit .ts", exe: tsunJit, args: (f) => ["run", f], source: (p) => p.typed },
  { name: "qjs", exe: join(bench, "engines/qjs.exe"), args: (f) => [f], source: (p) => p.plain },
  // -O: the bytecode React Native ships (hermesc -O); compiled before `main` runs. No host calls.
  { name: "hermes", exe: hermesExe, args: (f) => ["-O", "-w", f], source: (p) => (p.table === "host" ? undefined : p.plain), prelude: HERMES_PRELUDE },
  { name: "v8-jitless", exe: "node", args: (f) => ["--jitless", f], source: (p) => p.plain, prelude: PRELUDE, nodeHost: true },
  { name: "v8", exe: "node", args: (f) => [f], source: (p) => p.plain, prelude: PRELUDE, nodeHost: true },
  { name: "native", exe: nativeExe, args: (f) => [f], source: (p) => p.native, native: true },
].filter((e) => !e.exe.includes(root) || existsSync(e.exe));

const nativeNames = new Set([
  "array", "classes", "collections", "concat", "fib", "intloop", "json", "mandelbrot", "mat4", "mat4struct",
  "nbody", "parser", "particles", "raysphere", "sort", "vecmath",
]);
const typedOf = (dir: string, name: string) => {
  const f = join(dir, name + ".ts");
  return existsSync(f) ? f : undefined;
};

const programs: Program[] = [];
for (const f of readdirSync(bench).filter((f) => f.endsWith(".js") && f !== "driver.js").sort()) {
  const name = f.slice(0, -3);
  programs.push({
    name,
    table: "programs",
    plain: join(bench, f),
    typed: typedOf(join(bench, "typed"), name),
    native: nativeNames.has(name) ? name : undefined,
  });
}
const hc = join(bench, "hostcalls");
const hostRows: [string, string | undefined, string | undefined, string][] = [
  // name, the plain and typed program (by file name), the native program, the row's label
  ["empty", "empty", "hostcalls/empty", "the loop alone"],
  ["set4-prop", "set4-prop", undefined, "`set4`: `api.set4(...)`, a property of a global object"],
  ["set4-local", "set4-local", undefined, "`set4`: through a local (`const set4 = api.set4`)"],
  ["set4-import", "set4-import", undefined, "`set4`: imported from `host:bench`, declared"],
  ["set4-direct", undefined, "hostcalls/set4", "`set4`: called directly (Rust)"],
  ["matrix-prop", "matrix-prop", undefined, "`getMatrix`: `api.getMatrix(...)`"],
  ["matrix-local", "matrix-local", undefined, "`getMatrix`: through a local"],
  ["matrix-import", "matrix-import", undefined, "`getMatrix`: imported, declared"],
  ["matrix-direct", undefined, "hostcalls/matrix", "`getMatrix`: called directly (Rust)"],
  ["setter-scale", "setter-scale", undefined, "a typed setter calling `set4` (`node.scale = 1.5`) from a loop that declares nothing"],
  ["setter-position", "setter-position", undefined, "the same of a vector (`node.position = v`: three small untyped helpers)"],
];
const hostLabel = (p: Program) => hostRows.find((r) => "host/" + r[0] === p.name)?.[3] ?? p.name;
for (const [name, file, native] of hostRows) {
  const plain = file && existsSync(join(hc, file + ".js")) ? join(hc, file + ".js") : undefined;
  programs.push({ name: "host/" + name, table: "host", plain, typed: file ? typedOf(hc, file) : undefined, native });
}
const emptyJs = join(tmp, "startup-empty.js");
writeFileSync(emptyJs, "function main() {\n  return 0;\n}\n");
programs.push({ name: "startup", table: "startup", plain: emptyJs, typed: emptyJs.replace(/\.js$/, ".ts"), native: "empty" });
writeFileSync(emptyJs.replace(/\.js$/, ".ts"), "function main() {\n  return 0;\n}\n");

const selected = programs.filter((p) => !filter || p.name.includes(filter) || p.table === "startup");

type Run = { ms: number; wall: number; sum: number } | { error: string };
type Results = Record<string, Record<string, Run[]>>;

const driver = readFileSync(join(bench, "driver.js"), "utf8");

// The file an engine runs: the program, the driver, and the prelude the engine needs.
function prepare(e: Engine, p: Program, src: string): string {
  if (e.native) return src;
  const host = p.table === "host";
  const pre = (e.prelude ?? "") + (host && e.nodeHost ? NODE_HOST : "");
  const ext = src.endsWith(".ts") ? ".ts" : ".js";
  const file = join(tmp, `${p.name.replaceAll("/", "-")}.${e.name}${ext}`);
  writeFileSync(file, pre + readFileSync(src, "utf8") + "\n" + driver);
  return file;
}

function runOnce(e: Engine, p: Program, file: string): Run {
  const env = { ...process.env, ...(p.table === "host" && !e.native ? { TSUN_HOST: "bench" } : {}) };
  const t0 = performance.now();
  const r = spawnSync(e.exe, e.args(file), { encoding: "utf8", env });
  const wall = performance.now() - t0;
  const lines = (r.stdout ?? "").trim().split(/\r?\n/);
  if (r.status !== 0 || lines.length < 2) {
    return { error: ((r.stderr ?? "").trim().split(/\r?\n/)[0] || `exit ${r.status}`).slice(0, 200) };
  }
  return { ms: Number(lines[lines.length - 1]), wall, sum: Number(lines[lines.length - 2]) };
}

let results: Results = {};
let meta: Record<string, string> = {};
if (load) {
  const saved = JSON.parse(readFileSync(load, "utf8"));
  results = saved.results;
  meta = saved.meta;
} else {
  const sh = (cmd: string, a: string[]) => (spawnSync(cmd, a, { encoding: "utf8", cwd: root }).stdout ?? "").trim();
  const qjsVersion = (() => {
    try {
      const lecodes = process.env.LECODES ?? "C:/Users/Den/Desktop/LeCodes/lecodes-next";
      return readFileSync(join(lecodes, "runtime/native/quickjs/VERSION.txt"), "utf8").trim();
    } catch {
      return "?";
    }
  })();
  meta = {
    date: new Date().toISOString().slice(0, 10),
    tsundere: sh("git", ["rev-parse", "--short", "HEAD"]) + (sh("git", ["status", "--porcelain"]) ? " (with uncommitted changes)" : ""),
    node: sh("node", ["--version"]),
    v8: sh("node", ["-p", "process.versions.v8"]),
    quickjs: qjsVersion,
    hermes: (() => {
      try {
        return readFileSync(join(bench, "engines/hermes.version"), "utf8").trim();
      } catch {
        return "?";
      }
    })(),
    rustc: sh("rustc", ["--version"]),
    cpu: sh("powershell", ["-NoProfile", "-Command", "(Get-CimInstance Win32_Processor).Name"]),
    os: sh("powershell", ["-NoProfile", "-Command", "(Get-CimInstance Win32_OperatingSystem).Caption"]),
    rounds: String(rounds),
  };
  const jobs: { e: Engine; p: Program; file: string }[] = [];
  for (const p of selected) {
    for (const e of engines) {
      const src = e.source(p);
      if (src) jobs.push({ e, p, file: prepare(e, p, src) });
    }
  }
  for (let round = 0; round < rounds; round++) {
    const t0 = performance.now();
    for (const { e, p, file } of jobs) {
      ((results[p.name] ??= {})[e.name] ??= []).push(runOnce(e, p, file));
    }
    console.error(`round ${round + 1}/${rounds}: ${((performance.now() - t0) / 1000).toFixed(1)} s`);
  }
  if (save) writeFileSync(save, JSON.stringify({ meta, results }, null, 1));
}

// ---------------------------------------------------------------------------------------------
// The tables.

const ok = (runs: Run[] | undefined) => (runs ?? []).filter((r): r is Exclude<Run, { error: string }> => !("error" in r));
const median = (xs: number[]) => {
  const s = [...xs].sort((a, b) => a - b);
  return s.length % 2 ? s[(s.length - 1) / 2] : (s[s.length / 2 - 1] + s[s.length / 2]) / 2;
};
const fmt = (x: number) => (x >= 100 ? x.toFixed(0) : x >= 10 ? x.toFixed(1) : x >= 1 ? x.toFixed(2) : x.toFixed(3));
const engineNames = engines.map((e) => e.name);
const shown = (names: string[], rows: Program[]) => names.filter((n) => rows.some((p) => results[p.name]?.[n]));

let bad = false;
const mismatch = new Set<string>();
for (const p of selected) {
  const sums: [string, number][] = [];
  for (const [n, runs] of Object.entries(results[p.name] ?? {})) {
    for (const r of runs) {
      if ("error" in r) {
        console.log(`${p.name} / ${n}: ${r.error}`);
        bad = true;
        break;
      }
    }
    const good = ok(runs);
    if (good.length) sums.push([n, good[0].sum]);
  }
  // Host rows of one function share their checksum with the direct call's row.
  const ref = sums[0]?.[1];
  for (const [n, s] of sums) {
    if (!(Math.abs(s - ref) <= 1e-9 * Math.max(1, Math.abs(ref)))) {
      console.log(`CHECKSUM MISMATCH in ${p.name}: ${n} = ${s}, ${sums[0][0]} = ${ref}`);
      mismatch.add(p.name);
      bad = true;
    }
  }
}

function table(title: string, rows: Program[], cell: (runs: Run[] | undefined, p: Program) => string, label = (p: Program) => p.name) {
  const cols = shown(engineNames, rows);
  if (!rows.length || !cols.length) return;
  console.log(`\n${title}\n`);
  const head = (n: string) => engines.find((e) => e.name === n)?.label ?? n;
  console.log(`| | ${cols.map(head).join(" | ")} |`);
  console.log(`|---|${cols.map(() => "---").join("|")}|`);
  for (const p of rows) {
    const cells = cols.map((n) => cell(results[p.name]?.[n], p));
    console.log(`| ${label(p)}${mismatch.has(p.name) ? " (checksums differ)" : ""} | ${cells.join(" | ")} |`);
  }
}

const progRows = selected.filter((p) => p.table === "programs");
const hostRowsSel = selected.filter((p) => p.table === "host");
const startRows = selected.filter((p) => p.table === "startup");
const best = (runs: Run[] | undefined, key: "ms" | "wall") => Math.min(...ok(runs).map((r) => r[key]));
const med = (runs: Run[] | undefined, key: "ms" | "wall") => median(ok(runs).map((r) => r[key]));
const has = (runs: Run[] | undefined) => ok(runs).length > 0;
const errCell = (runs: Run[] | undefined) => (runs && runs.length && !has(runs) ? "error" : "");

console.log(`Measured ${meta.date}, ${meta.rounds} rounds. tsundere ${meta.tsundere}; node ${meta.node} (V8 ${meta.v8}); QuickJS ${meta.quickjs}; Hermes ${meta.hermes ?? "?"}; ${meta.rustc}; ${meta.cpu}, ${meta.os}.`);

table("Programs, ms (best of the rounds; timed inside the program):", progRows, (r) => (has(r) ? fmt(best(r, "ms")) : errCell(r)));
table("Programs, ms (median of the rounds):", progRows, (r) => (has(r) ? fmt(med(r, "ms")) : errCell(r)));

const ns = (ms: number) => (ms * 1e6) / HOST_CALLS;
table("Host calls, ns per iteration (best; the loop with no call is the first row):", hostRowsSel, (r) =>
  has(r) ? fmt(ns(best(r, "ms"))) : errCell(r), hostLabel);
table("Host calls, ns per iteration (median):", hostRowsSel, (r) => (has(r) ? fmt(ns(med(r, "ms"))) : errCell(r)), hostLabel);

table("Start-up: an empty program's whole process, ms (best / median):", startRows, (r) =>
  has(r) ? `${fmt(best(r, "wall"))} / ${fmt(med(r, "wall"))}` : errCell(r), () => "empty program");

table("Outside the timed part (process wall time less the timed `main`), ms, best:", progRows, (r) =>
  has(r) ? fmt(Math.min(...ok(r).map((x) => x.wall - x.ms))) : errCell(r));

// Ratios: tsundere's number is the typed program on the JIT where one exists, else the plain
// program on the JIT build.
if (!progRows.length) process.exit(bad ? 1 : 0);
console.log("\nRatios (the other engine's time / tsundere's, best times; above 1: tsundere is faster):\n");
const cols = ["JIT speed-up", "qjs", "hermes", "v8-jitless", "v8", "native"];
console.log(`| | tsundere ran | ${cols.join(" | ")} |`);
console.log(`|---|---|${cols.map(() => "---").join("|")}|`);
// The logs of the ratios, for the geometric means: of every program, of the typed ones, of the plain.
const logs: Record<string, Record<string, number[]>> = {};
const push = (group: string, col: string, v: number) => ((logs[group] ??= {})[col] ??= []).push(Math.log(v));
for (const p of progRows) {
  const r = results[p.name] ?? {};
  const typed = has(r["tsun-typed-jit"]);
  const t = typed ? best(r["tsun-typed-jit"], "ms") : best(r["tsun-jit"], "ms");
  const interp = typed ? best(r["tsun-typed"], "ms") : best(r["tsun"], "ms");
  const vals: (number | undefined)[] = [
    interp / t,
    has(r.qjs) ? best(r.qjs, "ms") / t : undefined,
    has(r.hermes) ? best(r.hermes, "ms") / t : undefined,
    has(r["v8-jitless"]) ? best(r["v8-jitless"], "ms") / t : undefined,
    has(r.v8) ? best(r.v8, "ms") / t : undefined,
    has(r.native) ? best(r.native, "ms") / t : undefined,
  ];
  vals.forEach((v, i) => {
    if (v === undefined || !isFinite(v)) return;
    push("every program", cols[i], v);
    push(typed ? "the typed programs" : "the plain programs", cols[i], v);
  });
  console.log(`| ${p.name} | ${typed ? "typed" : "plain"} | ${vals.map((v) => (v === undefined || !isFinite(v) ? "" : v.toFixed(2))).join(" | ")} |`);
}
const geo = (xs: number[] | undefined) => (xs?.length ? Math.exp(xs.reduce((a, b) => a + b, 0) / xs.length).toFixed(2) : "");
for (const group of ["every program", "the typed programs", "the plain programs"]) {
  if (logs[group]) console.log(`| geometric mean, ${group} | | ${cols.map((c) => geo(logs[group][c])).join(" | ")} |`);
}

process.exit(bad ? 1 : 0);

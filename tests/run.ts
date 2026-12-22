// The regression net: `bun tests/run.ts [filter] [--bless] [--skipped] [--stale-ok] [--exec a,b]`.
//
// Every case in tests/cases (`<topic>.js`, or `<topic>.ts` for declared types) prints its results
// with `print(...)`. Its expected stdout is `<topic>.out` next to it, produced by the oracle, node,
// running the case as an ES module (.mjs / .mts: strict, TypeScript transformed: types stripped,
// `enum` lowered, `--experimental-transform-types`) after a prelude that
// gives the globals their JS meaning (`--bless [filter]` regenerates them; a normal run needs no
// node). A case that imports a host's functions (`import { f } from "host:test"`) gets
// tests/host/loader.mjs, which resolves `host:<bridge>` to the model tests/host/<bridge>.mjs. Output is compared line by line, CRLF taken as LF. A case's leading comment lines may
// hold:
//
//   // @error: <substring>    must fail to compile (`<exe> dis`): exit != 0, stderr has it. No .out.
//   // @uncaught: <substr>    ends with an exception no handler catches: exit 1, stderr has it (the
//                             stats executors still require `0 live`); stdout is compared too
//                             (node blesses it, exiting with 1 as well).
//   // @engine: <reason>      the expected stdout is this engine's, written by hand, where it
//                             differs from node's by design (when a weakly held object goes):
//                             `--bless` leaves the .out alone.
//   // @jit: <name>, ...      on the `jit` executor, `TSUN_DERE_LOG=1` must report each of these
//                             functions compiled: a case that exists to exercise the JIT fails
//                             when the JIT stops compiling it. `a inlines b`: a compile of `a`
//                             compiled the callee `b` into it (docs/jit.md, "Inlined callees").
//                             `a reads Map.get`: a compile of `a` made a call of that builtin a
//                             read of its receiver's table (docs/jit.md, "Reads of a map").
//                             `a removes b`: and made no instance an argument of it held there
//                             ("Objects made for a body"). The line may repeat.
//   // @skip: <reason>        a known failure (a bug or a missing feature): not run, listed at the
//                             end. These are the bug reports: the case stays as it should be.
//   // @skip(jit,stats): <r>  the same, on those executors only. A name also covers the executors
//                             of its family: `stats` every one that checks the counts, `jit`
//                             every one that runs compiled code.
//   // @env: NAME=value       an environment variable for every run of the case, node's (--bless)
//                             and each executor's: `TZ=UTC` makes node's local time UTC, which is
//                             the engine's. The line may repeat.
//
// `--skipped` runs the skipped cases too and reports which of them pass now, and, apart from the
// ordinary mismatches, the ones that crash (a signal, an access violation, an abort).
//
// The run fails when no executor binary exists, and when a binary is older than the newest
// source under crates/ (a stale build tests old code): `--stale-ok` runs it anyway.
//
// Executors (one whose binary is missing is skipped); the binaries are the release profile's, or
// with TSUN_CARGO_PROFILE=<name> those of that cargo profile, under target/.../<name>/ instead
// of target/.../release/ (tests/check.sh's `check-fast`):
//   tsun             target/release/tsun-dev.exe                tail-call dispatch
//   verify           the same with TSUN_VERIFY=1: every module the bytecode verifier accepts
//   bytecode         the same with TSUN_BYTECODE=1: every script through a bytecode file
//   tree             the same with TSUN_TREE=1: every script's tree compiled as a bundler's is
//   loop             target/loop/release/tsun-dev.exe           loop dispatch
//   stats            target/stats/release/tsun-dev.exe --stats  also requires `0 live`: counts balance
//   jit              target/jit/release/tsun-dev.exe            + the Cranelift JIT (--features dere)
//   jit-off          the same with TSUN_DERE=0
//   jit-fuel1/7/100  the same with TSUN_DERE_FUEL=n: compiled code leaves every n instructions,
//                    and every third guard takes its slow path
//   jit-all          the same with TSUN_DERE_ALL=1: every function compiled, typed or not
//   jit-all-fuel7    both
//   jit-kept         TSUN_DERE_ALL=1 with TSUN_DERE_BORROW=check: each read of an uncounted
//                    register tested to be of a live value; jit-kept-fuel3 with TSUN_DERE_FUEL=3 too
//   jit-counted      TSUN_DERE_ALL=1 with TSUN_DERE_BORROW=0: no uncounted register
//   jit-stats        target/jit-stats/release/tsun-dev.exe --stats (--features dere,stats)
//   jit-stats-fuel7  the same with TSUN_DERE_FUEL=7
//   inline           target/release/tsun-dev.exe with TSUN_INLINE_OWN=2 and TSUN_VERIFY=1: every
//                    method and getter a class declares first under its name inlined where it may
//                    be, behind its guard (docs/language.md, "Inlined calls")
//   jit-inline       the JIT's with TSUN_INLINE_OWN=2, TSUN_DERE_ALL=1 and TSUN_DERE_FUEL=7
//
// The binaries can be rebuilt while this runs: a run that cannot start, or whose binary changed
// under it, is retried.

import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { tmpdir, cpus } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { spawn } from "node:child_process";

const root = resolve(import.meta.dir, "..");
const casesDir = join(root, "tests", "cases");
// A directory of this checkout's own: two checkouts (a worktree next to the main one) run at once.
const tmp = join(tmpdir(), "tsun-tests-" + Bun.hash(root).toString(36));
mkdirSync(tmp, { recursive: true });

const args = process.argv.slice(2);
const bless = args.includes("--bless");
const runSkipped = args.includes("--skipped");
const staleOk = args.includes("--stale-ok");
const execAt = args.indexOf("--exec");
const execOnly = execAt >= 0 ? args[execAt + 1].split(",") : undefined;
const filter = args.find((a, i) => !a.startsWith("--") && (execAt < 0 || i !== execAt + 1));

const PRELUDE =
  'const print = (...a) => console.log(a.map(String).join(" ")); const now = () => performance.now(); ' +
  "const f64 = (x) => +x; const i32 = (x) => x | 0;\n";

const TIMEOUT_MS = 20000;

// `family`: the @skip names that cover this executor besides its own.
type Executor = { name: string; exe: string; pre: string[]; env?: Record<string, string>; stats?: boolean; family?: string[] };

const profile = process.env.TSUN_CARGO_PROFILE || "release";
/** The tsun-dev a target directory holds, of the profile. */
const build = (dir: string) => join(root, dir, profile, process.platform === "win32" ? "tsun-dev.exe" : "tsun-dev");
const tsunExe = build("target");
const jitExe = build("target/jit");
const jitStatsExe = build("target/jit-stats");
const allExecutors: Executor[] = [
  { name: "tsun", exe: tsunExe, pre: [] },
  // The verifier accepts everything the compiler emits (a rejection ends the run with its reason).
  { name: "verify", exe: tsunExe, pre: [], env: { TSUN_VERIFY: "1" } },
  { name: "bytecode", exe: tsunExe, pre: [], env: { TSUN_BYTECODE: "1" } },
  // The tree path a bundler takes (`tsundere_vm::bundler::bytecode_tree`): the same results, and for one file the
  // same stacks, as the text's.
  { name: "tree", exe: tsunExe, pre: [], env: { TSUN_TREE: "1" } },
  { name: "loop", exe: build("target/loop"), pre: [] },
  { name: "stats", exe: build("target/stats"), pre: ["--stats"], stats: true },
  { name: "jit", exe: jitExe, pre: [], env: { TSUN_DERE_LEFT: "2", TSUN_DERE_WAIT: "2", TSUN_DERE_SHARE: "10" } },
  { name: "jit-off", exe: jitExe, pre: [], env: { TSUN_DERE: "0" } },
  ...[1, 7, 100].map((n) => ({ name: `jit-fuel${n}`, exe: jitExe, pre: [], env: { TSUN_DERE_FUEL: String(n), TSUN_DERE_WAIT: "2", TSUN_DERE_SHARE: "10" }, family: ["jit"] })),
  // Every function compiled, typed or not (`TSUN_DERE_ALL=1`): every instruction the JIT runs.
  // With the fuel, the calls of a callee known where it runs are made at the site too
  // (`TSUN_DERE_INLINE_CALLS=1`), which nothing else runs now.
  { name: "jit-all", exe: jitExe, pre: [], env: { TSUN_DERE_ALL: "1", TSUN_DERE_LEFT: "2", TSUN_DERE_WAIT: "2" }, family: ["jit"] },
  { name: "jit-all-fuel7", exe: jitExe, pre: [], env: { TSUN_DERE_ALL: "1", TSUN_DERE_LEFT: "2", TSUN_DERE_WAIT: "2", TSUN_DERE_FUEL: "7", TSUN_DERE_INLINE_CALLS: "1" }, family: ["jit"] },
  // Uncounted values (docs/jit.md, "Uncounted values"): every read of one tested to be of a live
  // value (`TSUN_DERE_BORROW=check`), with every function compiled, and with exits and slow paths
  // forced; and none made (`TSUN_DERE_BORROW=0`), the code a comparison measures against.
  { name: "jit-kept", exe: jitExe, pre: [], env: { TSUN_DERE_BORROW: "check", TSUN_DERE_ALL: "1", TSUN_DERE_LEFT: "2", TSUN_DERE_WAIT: "2" }, family: ["jit"] },
  { name: "jit-kept-fuel3", exe: jitExe, pre: [], env: { TSUN_DERE_BORROW: "check", TSUN_DERE_ALL: "1", TSUN_DERE_LEFT: "2", TSUN_DERE_WAIT: "2", TSUN_DERE_FUEL: "3" }, family: ["jit"] },
  { name: "jit-counted", exe: jitExe, pre: [], env: { TSUN_DERE_BORROW: "0", TSUN_DERE_ALL: "1", TSUN_DERE_LEFT: "2", TSUN_DERE_WAIT: "2" }, family: ["jit"] },
  { name: "jit-stats", exe: jitStatsExe, pre: ["--stats"], env: { TSUN_DERE_SHARE: "10" }, stats: true, family: ["jit", "stats"] },
  { name: "jit-stats-fuel7", exe: jitStatsExe, pre: ["--stats"], env: { TSUN_DERE_FUEL: "7", TSUN_DERE_SHARE: "10" }, stats: true, family: ["jit", "stats"] },
  // Inlined bodies behind their guards wherever the compiler's own guess names a target
  // (`TSUN_INLINE_OWN=2`, test scaffolding): every case gives what its calls give.
  { name: "inline", exe: tsunExe, pre: [], env: { TSUN_INLINE_OWN: "2", TSUN_VERIFY: "1" }, family: ["inline"] },
  { name: "jit-inline", exe: jitExe, pre: [], env: { TSUN_INLINE_OWN: "2", TSUN_DERE_ALL: "1", TSUN_DERE_LEFT: "2", TSUN_DERE_WAIT: "2", TSUN_DERE_FUEL: "7" }, family: ["jit", "inline"] },
];

type Case = {
  name: string; // file name, e.g. num-modulo.js
  file: string;
  out: string; // the .out path
  error?: string;
  uncaught?: string;
  engine?: string;
  // functions the JIT must compile (@jit)
  jit: string[];
  // executor name -> reason; "*" = all executors
  skip: Map<string, string>;
  // @env: the variables every run of the case gets
  env: Record<string, string>;
};

function parseCase(name: string): Case {
  const file = join(casesDir, name);
  const c: Case = { name, file, out: file.replace(/\.(js|ts)$/, ".out"), jit: [], skip: new Map(), env: {} };
  for (const line of readFileSync(file, "utf8").split(/\r?\n/)) {
    const m = /^\/\/ @(error|uncaught|engine|jit|skip|env)(?:\(([^)]*)\))?: (.*)$/.exec(line);
    if (!m) break;
    if (m[1] === "error") c.error = m[3].trim();
    else if (m[1] === "env") {
      const [k, ...v] = m[3].trim().split("=");
      c.env[k] = v.join("=");
    } else if (m[1] === "uncaught") c.uncaught = m[3].trim();
    else if (m[1] === "engine") c.engine = m[3].trim();
    else if (m[1] === "jit") c.jit.push(...m[3].split(",").map((s) => s.trim()).filter((s) => s));
    else for (const e of m[2] ? m[2].split(",").map((s) => s.trim()) : ["*"]) c.skip.set(e, m[3].trim());
  }
  return c;
}

/** Whether node blesses the case: it has an expected output (it is not an @error case). */
const hasOut = (c: Case) => c.error === undefined;

/** Whether `--bless` writes the case's expected output (not one whose output is the engine's own). */
const blessed = (c: Case) => hasOut(c) && c.engine === undefined;

/** The executor on which @jit is checked: the JIT with nothing forced. */
const JIT_LOG_EXECUTOR = "jit";

const cases = readdirSync(casesDir)
  .filter((f) => /\.(js|ts)$/.test(f))
  .filter((f) => !filter || f.includes(filter))
  .sort()
  .map(parseCase);

type Result = { status: number | null; signal: string | null; stdout: string; stderr: string; timedOut: boolean; spawnError?: string };

function exec(exe: string, argv: string[], env?: Record<string, string>): Promise<Result> {
  return new Promise((done) => {
    let stdout = "";
    let stderr = "";
    let timedOut = false;
    const p = spawn(exe, argv, { env: { ...process.env, ...env }, windowsHide: true });
    const timer = setTimeout(() => {
      timedOut = true;
      p.kill();
    }, TIMEOUT_MS);
    p.stdout.setEncoding("utf8").on("data", (d) => (stdout += d));
    p.stderr.setEncoding("utf8").on("data", (d) => (stderr += d));
    p.on("error", (e) => {
      clearTimeout(timer);
      done({ status: null, signal: null, stdout, stderr, timedOut, spawnError: String(e) });
    });
    p.on("close", (status, signal) => {
      clearTimeout(timer);
      done({ status, signal, stdout, stderr, timedOut });
    });
  });
}

const mtime = (f: string) => (existsSync(f) ? statSync(f).mtimeMs : -1);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Runs an executor, retrying while its binary is missing, cannot start or changes under the run. */
async function execStable(e: Executor, argv: string[], env?: Record<string, string>): Promise<Result> {
  let r: Result | undefined;
  for (let attempt = 0; attempt < 20; attempt++) {
    const before = mtime(e.exe);
    if (before >= 0) {
      r = await exec(e.exe, argv, { ...e.env, ...env });
      if (!r.spawnError && mtime(e.exe) === before) return r;
    }
    await sleep(500);
  }
  return r ?? { status: null, signal: null, stdout: "", stderr: "", timedOut: false, spawnError: `${e.exe} is missing` };
}

/** The newest source of a binary: crates/<crate>/src, its Cargo.toml and build.rs (not its tests,
 * which no binary contains), for every crate but `except` (crates/jit is linked only with the
 * `dere` feature). */
function newestSource(except: string[]): { file: string; ms: number } {
  let newest = { file: "", ms: -1 };
  const visit = (path: string) => {
    const st = statSync(path);
    // The core's half of the JIT is compiled with its `jit` feature alone: no other build reads it.
    if (st.isDirectory() && except.includes("jit") && path === join(root, "crates", "core", "src", "interp", "jit")) return;
    if (st.isDirectory()) for (const f of readdirSync(path)) visit(join(path, f));
    else if (st.mtimeMs > newest.ms) newest = { file: path, ms: st.mtimeMs };
  };
  const crates = join(root, "crates");
  for (const c of readdirSync(crates).filter((c) => !except.includes(c))) {
    for (const part of ["src", "Cargo.toml", "build.rs"]) {
      const p = join(crates, c, part);
      if (existsSync(p)) visit(p);
    }
  }
  return newest;
}

async function pool<T>(items: T[], n: number, f: (x: T) => Promise<void>) {
  let next = 0;
  await Promise.all(
    Array.from({ length: Math.min(n, items.length) }, async () => {
      while (next < items.length) await f(items[next++]);
    }),
  );
}

const lines = (s: string) => s.replace(/\r\n/g, "\n").split("\n");
const show = (s: string | undefined) => (s === undefined ? "<missing>" : JSON.stringify(s));

// Bun reports only the low byte of a Windows exit status: these are the crashes behind it (the
// binaries themselves exit with 0, 1 or 2).
const CRASHES: Record<number, string> = {
  5: "crash: access violation (0xC0000005)",
  253: "crash: stack overflow (0xC00000FD)",
  9: "crash: abort / fast fail (0xC0000409)",
  29: "crash: illegal instruction (0xC000001D)",
};

/** The stderr lines that are the program's, not the JIT log's or the count balance's. */
const errLines = (r: Result) =>
  r.stderr
    .trim()
    .split(/\r?\n/)
    .filter((l) => l && !l.startsWith("cells:") && !l.startsWith("tsundere-jit:"));

/** Whether the run ended in a crash: a signal (not our timeout's) or, on Windows, a crash status. */
const crashed = (r: Result) =>
  !r.timedOut && !r.spawnError && (r.signal !== null || (process.platform === "win32" && CRASHES[r.status ?? 0] !== undefined));

function describeExit(r: Result): string {
  if (r.spawnError) return r.spawnError;
  if (r.timedOut) return `timeout after ${TIMEOUT_MS} ms`;
  const s = r.status ?? 0;
  const crash = process.platform === "win32" ? CRASHES[s] : undefined;
  const msg = errLines(r)[0];
  return `exit ${r.status}${crash ? ` ${crash}` : ""}${r.signal ? ` ${r.signal}` : ""}${msg ? `: ${msg}` : ""}`;
}

/** The first line where the output differs from the expected one. */
function diffOut(expected: string, r: Result): string | undefined {
  const want = lines(expected);
  const got = lines(r.stdout);
  for (let i = 0; i < Math.max(want.length, got.length); i++) {
    if (want[i] !== got[i]) return `line ${i + 1}: expected ${show(want[i])} / got ${show(got[i])}`;
  }
  return undefined;
}

/** Why a run of `c` does not match, or undefined when it does. */
function check(c: Case, e: Executor, r: Result, expected: string): string | undefined {
  if (c.error !== undefined) {
    if (r.spawnError || r.timedOut) return describeExit(r);
    if (r.status === 0) return `compiled, expected an error containing ${show(c.error)}`;
    if (!r.stderr.includes(c.error)) return `wrong error: ${r.stderr.trim()} (expected ${show(c.error)})`;
    return undefined;
  }
  const diff = diffOut(expected, r);
  if (c.uncaught !== undefined) {
    if (r.spawnError || r.timedOut) return describeExit(r);
    if (r.status !== 1) return `${describeExit(r)}; expected exit 1 with an uncaught ${show(c.uncaught)}${diff ? `; ${diff}` : ""}`;
    if (!r.stderr.includes(c.uncaught)) return `wrong error: ${errLines(r).join(" / ")} (expected ${show(c.uncaught)})`;
    if (diff) return diff;
    return checkJit(c, e, r) ?? checkCells(e, r);
  }
  const failed = r.status !== 0 || r.spawnError || r.timedOut;
  if (failed) return `${describeExit(r)}${diff ? `; ${diff}` : ""}`;
  if (diff) return diff;
  return checkJit(c, e, r) ?? checkCells(e, r);
}

/** On the executor that logs the JIT: every function the case names in @jit was compiled. */
function checkJit(c: Case, e: Executor, r: Result): string | undefined {
  if (e.name !== JIT_LOG_EXECUTOR || c.jit.length === 0) return undefined;
  const compiled = new Set([...r.stderr.matchAll(/^tsundere-jit: compiled (\S+) \(/gm)].map((m) => m[1]));
  // `caller inlines callee`: a compile of the caller that compiled the callee into it.
  const inlined = (f: string) => {
    const [caller, callee] = f.split(" inlines ").map((s) => s.trim());
    return [...r.stderr.matchAll(/^tsundere-jit: compiled (\S+) \(.*; inlined \(\d+ instructions\): (.*)$/gm)].some(
      (m) => m[1] === caller && m[2].split(/[\s,\[\]]+/).some((s) => s.startsWith(callee + "@")),
    );
  };
  // `caller reads Map.get`: a compile of the caller that reads the builtin's table itself.
  const reads = (f: string) => {
    const [caller, builtin] = f.split(" reads ").map((s) => s.trim());
    return [...r.stderr.matchAll(/^tsundere-jit: compiled (\S+) \(.*; reads: (.*)$/gm)].some((m) => m[1] === caller && m[2].split(/[\s,]+/).some((s) => s.startsWith(builtin + "@")));
  };
  // `caller removes callee`: such a compile that made no instance its argument held (`b@pc (no new@pc)`).
  const removed = (f: string) => {
    const [caller, callee] = f.split(" removes ").map((s) => s.trim());
    return [...r.stderr.matchAll(/^tsundere-jit: compiled (\S+) \(.*; inlined \(\d+ instructions\): (.*)$/gm)].some(
      (m) => m[1] === caller && m[2].split(/[,\[\]]+/).some((s) => s.trim().startsWith(callee + "@") && s.includes(" (no new@")),
    );
  };
  const missing = c.jit.filter((f) => (f.includes(" inlines ") ? !inlined(f) : f.includes(" removes ") ? !removed(f) : f.includes(" reads ") ? !reads(f) : !compiled.has(f)));
  if (missing.length) return `the JIT did not compile ${missing.map((f) => `\`${f}\``).join(", ")} (@jit; \`a inlines b\`: a with b compiled into it; \`a removes b\`: and no instance made for it; \`a reads Map.get\`: a reading the map itself)`;
  return undefined;
}

/** On a stats executor: the counts balance, nothing is live at the end (`release_module` frees the
 * runtime's own cells too). */
function checkCells(e: Executor, r: Result): string | undefined {
  if (!e.stats) return undefined;
  const m = /cells: (\d+) allocated, (\d+) freed, (-?\d+) live/.exec(r.stderr);
  if (!m) return "no `cells:` line on stderr";
  if (m[3] !== "0") return `${m[3]} live, expected 0 (${m[1]} allocated, ${m[2]} freed)`;
  return undefined;
}

// ---------------------------------------------------------------------------------------------
// --bless: node writes the .out files

if (bless) {
  let bad = 0;
  await pool(
    cases.filter(blessed),
    cpus().length,
    async (c) => {
      const src = readFileSync(c.file, "utf8");
      const tmpFile = join(tmp, c.name.replace(/\.js$/, ".mjs").replace(/\.ts$/, ".mts"));
      writeFileSync(tmpFile, PRELUDE + src);
      // TypeScript's own run-time forms (`enum`) need node's transform, not only the stripping.
      const flags = c.name.endsWith(".ts") ? ["--experimental-transform-types", "--no-warnings"] : [];
      // A host's functions (`import { f } from "host:test"`): the models in tests/host.
      if (/from\s+["']host:/.test(src)) flags.push("--import", pathToFileURL(join(root, "tests", "host", "loader.mjs")).href);
      const r = await exec("node", [...flags, tmpFile], c.env);
      // An @uncaught case ends with an exception in node too: exit 1.
      const want = c.uncaught === undefined ? 0 : 1;
      if (r.status !== want) {
        console.log(`${c.name}: node failed: ${describeExit(r)}${want ? " (expected exit 1: an uncaught exception)" : ""}`);
        bad++;
        return;
      }
      writeFileSync(c.out, r.stdout.replace(/\r\n/g, "\n"));
    },
  );
  console.log(`blessed ${cases.filter(blessed).length - bad} cases${bad ? `, ${bad} failed in node` : ""}`);
  process.exit(bad ? 1 : 0);
}

// ---------------------------------------------------------------------------------------------
// The run

const executors = allExecutors.filter((e) => !execOnly || execOnly.includes(e.name));
const present = executors.filter((e) => existsSync(e.exe));
for (const e of executors) if (!present.includes(e)) console.log(`skipping ${e.name}: ${e.exe} not found`);
if (present.length === 0) {
  console.log("no executor binary found: nothing was tested (build them: CONTRIBUTING.md)");
  process.exit(1);
}
{
  const stale: string[] = [];
  for (const exe of new Set(present.map((e) => e.exe))) {
    const src = newestSource(exe === jitExe || exe === jitStatsExe ? [] : ["jit"]);
    if (mtime(exe) < src.ms) stale.push(`${exe} is older than ${src.file}`);
  }
  if (stale.length) {
    for (const s of stale) console.log(`stale: ${s}`);
    if (!staleOk) {
      console.log("rebuild them, or run with --stale-ok to test the old builds");
      process.exit(1);
    }
    console.log("--stale-ok: testing the old builds\n");
  }
}

type Tally = { pass: number; fail: number; skip: number };
const tally = new Map<string, Tally>(present.map((e) => [e.name, { pass: 0, fail: 0, skip: 0 }]));
const failures: string[] = [];
const nowPassing: string[] = [];
const skippedCrashes: string[] = [];
const skipReason = (c: Case, e: Executor) =>
  [e.name, ...(e.family ?? []), "*"].map((n) => c.skip.get(n)).find((r) => r !== undefined);

const jobs: { c: Case; e: Executor }[] = [];
for (const c of cases) for (const e of present) jobs.push({ c, e });

const t0 = performance.now();
await pool(jobs, Math.max(2, cpus().length), async ({ c, e }) => {
  const t = tally.get(e.name)!;
  const skipped = skipReason(c, e) !== undefined;
  if (skipped && !runSkipped) {
    t.skip++;
    return;
  }
  let expected = "";
  if (hasOut(c)) {
    if (!existsSync(c.out)) {
      if (skipped) t.skip++;
      else {
        t.fail++;
        failures.push(`${c.name} [${e.name}] no ${c.name.replace(/\.(js|ts)$/, ".out")}: run --bless`);
      }
      return;
    }
    expected = readFileSync(c.out, "utf8");
  }
  const argv = c.error !== undefined ? ["dis", c.file] : ["run", ...e.pre, c.file];
  const log = e.name === JIT_LOG_EXECUTOR && c.jit.length ? { TSUN_DERE_LOG: "1" } : undefined;
  const r = await execStable(e, argv, { ...c.env, ...log });
  const why = check(c, e, r, expected);
  if (skipped) {
    t.skip++;
    if (!why) nowPassing.push(`${c.name} [${e.name}]`);
    else if (crashed(r)) skippedCrashes.push(`${c.name} [${e.name}] ${why}`);
    else failures.push(`(skipped) ${c.name} [${e.name}] ${why}`);
    return;
  }
  if (why) {
    t.fail++;
    failures.push(`${c.name} [${e.name}] ${why}`);
  } else t.pass++;
});
const ms = performance.now() - t0;

failures.sort();
for (const f of failures) console.log(`FAIL ${f}`);
if (failures.length) console.log();

const skippedCases = cases.filter((c) => c.skip.size > 0);
if (skippedCases.length) {
  console.log("known failures (@skip):");
  for (const c of skippedCases) {
    for (const [e, reason] of c.skip) console.log(`  ${c.name}${e === "*" ? "" : ` [${e}]`}: ${reason}`);
  }
  console.log();
}
if (nowPassing.length) {
  console.log("skipped cases that pass now (remove their @skip):");
  for (const n of nowPassing.sort()) console.log(`  ${n}`);
  console.log();
}
if (skippedCrashes.length) {
  console.log("skipped cases that CRASH (a known failure should fail, not crash: a memory-safety bug?):");
  for (const n of skippedCrashes.sort()) console.log(`  ${n}`);
  console.log();
}

console.log("executor          pass  fail  skip");
for (const [name, t] of tally) {
  console.log(`${name.padEnd(16)}${String(t.pass).padStart(6)}${String(t.fail).padStart(6)}${String(t.skip).padStart(6)}`);
}
const realFailures = failures.filter((f) => !f.startsWith("(skipped)")).length;
console.log(`\n${cases.length} cases, ${present.length} executors, ${(ms / 1000).toFixed(1)} s${realFailures ? `, ${realFailures} failures` : ""}`);
process.exit(realFailures ? 1 : 0);

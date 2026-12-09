// The bytecode verifier's mutation fuzzer:
//
//   bun tests/verify-fuzz.ts [filter] [--seeds 1000] [--first 0] [--jobs 4] [--timeout 3000]
//                            [--max-mb 512] [--sample 1] [--out <file>]
//
// A case's `// @env: NAME=value` lines (tests/run.ts) are its scan's and its runs' environment:
// `TSUN_INLINE_OWN` gives the inline cases their guards to change.
//
// The engine is the fuzz build (`cargo build -j 4 --release -p tsun-dev --features mem-limit,fuzz
// --target-dir target/fuzz`; with TSUN_CARGO_PROFILE=<name>, that cargo profile's build of it in
// the same directory). For each case of tests/cases (not an @error one), `tsun-dev fuzz-scan`
// compiles it once and applies `--seeds` changes to its bytecode one at a time (`tsundere_core::fuzz`:
// an operand, an opcode, an AUX word, a jump, two instructions swapped, the code cut, the
// header's numbers, a handler, a captured variable's descriptor, a constant's kind, an array
// template's value, a slot's type, a signature, a class's field's kind, an object literal's slots'
// kinds, the import table), verifying each; every change the verifier accepts is then run in a process
// of its own (`tsun-dev fuzz-run`, an engine with tsun-dev's host functions and its bridge `test`), under the time limit and `TSUN_MAX_MB`, at most `--jobs` at a time.
//
// A run that ends is fine whatever it computed: exit 0, an uncaught exception (1), the tool's own
// exit (1, "tsun: error: ...": the engine out of memory), the memory limit (3), the time limit.
// Anything else (an access violation, an abort, a Rust panic: an internal error, a stack overflow)
// is a crash: a hole in the verifier, listed with the case, the seed and the change (`tsun-dev
// fuzz-show <case> <seed>` prints the changed bytecode).
//
// `--sample N` runs every Nth of the changes the verifier accepted, of each case (its first, its
// N+1th, ..., by seed): the same ones on every run. The scan still verifies every change; what is
// not run is the other N-1 of N accepted ones, so a hole that only a few changes reach is missed
// with a chance of about (1 - 1/N) for each of them.

import { readFileSync, readdirSync, writeFileSync, existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { spawn } from "node:child_process";

const root = resolve(import.meta.dir, "..");
const casesDir = join(root, "tests", "cases");
const args = process.argv.slice(2);
const opt = (name: string, fallback: string) => {
  const at = args.indexOf(name);
  return at >= 0 ? args[at + 1] : fallback;
};
const filter = args.find((a, i) => !a.startsWith("--") && !(i > 0 && args[i - 1].startsWith("--")));
const seeds = Number(opt("--seeds", "1000"));
const first = Number(opt("--first", "0"));
const jobs = Number(opt("--jobs", "4"));
const timeout = Number(opt("--timeout", "3000"));
const maxMb = opt("--max-mb", "512");
const sample = Number(opt("--sample", "1"));
const out = opt("--out", "");
const profile = process.env.TSUN_CARGO_PROFILE || "release";
const exe = join(root, "target/fuzz", profile, process.platform === "win32" ? "tsun-dev.exe" : "tsun-dev");
if (!existsSync(exe)) {
  const flag = profile === "release" ? "--release" : `--profile ${profile}`;
  throw new Error(`no ${exe}: cargo build -j 4 ${flag} -p tsun-dev --features mem-limit,fuzz --target-dir target/fuzz`);
}

type Result = { status: number | null; signal: string | null; stdout: string; stderr: string; timedOut: boolean };

/** A case's `// @env:` variables (its leading comment lines, as tests/run.ts reads them). */
function caseEnv(file: string): Record<string, string> {
  const env: Record<string, string> = {};
  for (const line of readFileSync(file, "utf8").split(/\r?\n/)) {
    const m = /^\/\/ @(\w+)(?:\([^)]*\))?: (.*)$/.exec(line);
    if (!m) break;
    if (m[1] === "env") {
      const [k, ...v] = m[2].trim().split("=");
      env[k] = v.join("=");
    }
  }
  return env;
}

function exec(argv: string[], limit: number, env: Record<string, string> = {}): Promise<Result> {
  return new Promise((done) => {
    let stdout = "";
    let stderr = "";
    let timedOut = false;
    const p = spawn(exe, argv, { env: { ...process.env, ...env, TSUN_MAX_MB: maxMb, TSUN_VERIFY: "" }, windowsHide: true });
    const timer = setTimeout(() => {
      timedOut = true;
      p.kill();
    }, limit);
    p.stdout.setEncoding("utf8").on("data", (d) => (stdout += d));
    p.stderr.setEncoding("utf8").on("data", (d) => (stderr += d));
    p.on("close", (status, signal) => {
      clearTimeout(timer);
      done({ status, signal, stdout, stderr, timedOut });
    });
  });
}

async function pool<T>(items: T[], n: number, f: (x: T) => Promise<void>) {
  let next = 0;
  await Promise.all(
    Array.from({ length: Math.min(n, items.length) }, async () => {
      while (next < items.length) await f(items[next++]);
    }),
  );
}

// Bun reports only the low byte of a Windows exit status.
const CRASHES: Record<number, string> = {
  5: "access violation (0xC0000005)",
  253: "stack overflow (0xC00000FD)",
  9: "abort / fast fail (0xC0000409)",
  29: "illegal instruction (0xC000001D)",
};

function classify(r: Result): string {
  if (r.timedOut) return "timeout";
  if (r.signal) return `crash: ${r.signal}`;
  const s = r.status ?? -1;
  if (process.platform === "win32" && CRASHES[s]) return `crash: ${CRASHES[s]}`;
  if (s === 0) return "ok";
  if (s === 3 && /over the memory limit/.test(r.stderr)) return "memory";
  if (s === 1 && /tsun: error:|tsun: over the memory limit/.test(r.stderr)) return "fatal";
  if (s === 1) return "uncaught";
  if (s === 10) return "rejected at run";
  return `crash: exit ${s}`;
}

const cases = readdirSync(casesDir)
  .filter((f) => /\.(js|ts)$/.test(f))
  .filter((f) => !filter || f.includes(filter))
  .filter((f) => !/^\/\/ @error:/m.test(readFileSync(join(casesDir, f), "utf8")))
  .sort();

const tally = { scanned: 0, rejected: 0, accepted: 0 };
const outcomes = new Map<string, number>();
const crashes: string[] = [];
const uncompiled: string[] = [];
const accepted: { file: string; seed: number; what: string }[] = [];
const t0 = performance.now();

await pool(cases, jobs, async (name) => {
  const file = join(casesDir, name);
  const r = await exec(["fuzz-scan", file, String(first), String(seeds)], 600000, caseEnv(file));
  const summary = /scanned (\d+) rejected (\d+) accepted (\d+)/.exec(r.stdout);
  // A case the compiler refuses (a known failure that is a compile error) has nothing to change.
  if (!summary && r.status === 2) {
    uncompiled.push(name);
    return;
  }
  if (!summary) {
    crashes.push(`${name}: the scan did not finish: ${classify(r)} ${r.stderr.trim().split("\n")[0] ?? ""}`);
    return;
  }
  tally.scanned += Number(summary[1]);
  tally.rejected += Number(summary[2]);
  tally.accepted += Number(summary[3]);
  for (const m of r.stdout.matchAll(/^accept (\d+) (.*)$/gm)) accepted.push({ file, seed: Number(m[1]), what: m[2].trim() });
});
console.log(`scanned ${tally.scanned} mutants of ${cases.length - uncompiled.length} cases: ${tally.rejected} rejected, ${tally.accepted} accepted (${((performance.now() - t0) / 1000).toFixed(1)} s)`);
if (uncompiled.length) console.log(`  not compiled (no bytecode to change): ${uncompiled.join(", ")}`);

// The sample: every `sample`th accepted change of each case, in the order of the seeds.
let runs = accepted;
if (sample > 1) {
  accepted.sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : a.seed - b.seed));
  let n = 0;
  runs = accepted.filter((m, i) => (n = i > 0 && accepted[i - 1].file === m.file ? n + 1 : 0) % sample === 0);
  console.log(`  the sample: every ${sample}th of each case, ${runs.length} of ${accepted.length}`);
}

let done = 0;
await pool(runs, jobs, async ({ file, seed, what }) => {
  const r = await exec(["fuzz-run", file, String(seed)], timeout, caseEnv(file));
  const kind = classify(r);
  outcomes.set(kind.startsWith("crash") ? "crash" : kind, (outcomes.get(kind.startsWith("crash") ? "crash" : kind) ?? 0) + 1);
  if (kind.startsWith("crash") || kind === "rejected at run") {
    const msg = r.stderr.trim().split(/\r?\n/).filter((l) => !l.startsWith("change:")).slice(0, 2).join(" / ");
    crashes.push(`${file.slice(casesDir.length + 1)} seed ${seed} [${what}]: ${kind}${msg ? `: ${msg}` : ""}`);
  }
  if (++done % 2000 === 0) console.log(`  ran ${done} of ${runs.length}`);
});

console.log(`ran ${runs.length} accepted mutants (${((performance.now() - t0) / 1000).toFixed(1)} s):`);
for (const [k, n] of [...outcomes].sort((a, b) => b[1] - a[1])) console.log(`  ${k.padEnd(16)} ${n}`);
if (crashes.length) {
  console.log(`\n${crashes.length} CRASHES (holes in the verifier):`);
  for (const c of crashes.sort()) console.log(`  ${c}`);
}
if (out) writeFileSync(out, JSON.stringify({ tally, ...(sample > 1 ? { sample, ran: runs.length } : {}), outcomes: Object.fromEntries(outcomes), crashes }, null, 2));
process.exit(crashes.length ? 1 : 0);

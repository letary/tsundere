// The bytecode verifier's mutation fuzzer:
//
//   bun tests/verify-fuzz.ts [filter] [--seeds 1000] [--first 0] [--jobs 4] [--timeout 3000]
//                            [--max-mb 512] [--out <file>]
//
// The engine is the fuzz build (`cargo build -j 4 --release -p tsun-dev --features mem-limit,fuzz
// --target-dir target/fuzz`). For each case of tests/cases (not an @error one), `tsun-dev fuzz-scan`
// compiles it once and applies `--seeds` changes to its bytecode one at a time (`tsundere_core::fuzz`:
// an operand, an opcode, an AUX word, a jump, two instructions swapped, the code cut, the
// header's numbers, a handler, a captured variable's descriptor, a constant's kind, an array
// template's value, a slot's type, a signature), verifying each; every change the verifier accepts is then run in a process
// of its own (`tsun-dev fuzz-run`), under the time limit and `TSUN_MAX_MB`, at most `--jobs` at a time.
//
// A run that ends is fine whatever it computed: exit 0, an uncaught exception (1), the tool's own
// exit (1, "tsun: error: ...": the engine out of memory), the memory limit (3), the time limit.
// Anything else (an access violation, an abort, a Rust panic: an internal error, a stack overflow)
// is a crash: a hole in the verifier, listed with the case, the seed and the change (`tsun-dev
// fuzz-show <case> <seed>` prints the changed bytecode).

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
const out = opt("--out", "");
const exe = join(root, "target/fuzz/release", process.platform === "win32" ? "tsun-dev.exe" : "tsun-dev");
if (!existsSync(exe)) throw new Error(`no ${exe}: cargo build -j 4 --release -p tsun-dev --features mem-limit,fuzz --target-dir target/fuzz`);

type Result = { status: number | null; signal: string | null; stdout: string; stderr: string; timedOut: boolean };

function exec(argv: string[], limit: number): Promise<Result> {
  return new Promise((done) => {
    let stdout = "";
    let stderr = "";
    let timedOut = false;
    const p = spawn(exe, argv, { env: { ...process.env, TSUN_MAX_MB: maxMb, TSUN_VERIFY: "" }, windowsHide: true });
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
  const r = await exec(["fuzz-scan", file, String(first), String(seeds)], 600000);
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

let done = 0;
await pool(accepted, jobs, async ({ file, seed, what }) => {
  const r = await exec(["fuzz-run", file, String(seed)], timeout);
  const kind = classify(r);
  outcomes.set(kind.startsWith("crash") ? "crash" : kind, (outcomes.get(kind.startsWith("crash") ? "crash" : kind) ?? 0) + 1);
  if (kind.startsWith("crash") || kind === "rejected at run") {
    const msg = r.stderr.trim().split(/\r?\n/).filter((l) => !l.startsWith("change:")).slice(0, 2).join(" / ");
    crashes.push(`${file.slice(casesDir.length + 1)} seed ${seed} [${what}]: ${kind}${msg ? `: ${msg}` : ""}`);
  }
  if (++done % 2000 === 0) console.log(`  ran ${done} of ${accepted.length}`);
});

console.log(`ran ${accepted.length} accepted mutants (${((performance.now() - t0) / 1000).toFixed(1)} s):`);
for (const [k, n] of [...outcomes].sort((a, b) => b[1] - a[1])) console.log(`  ${k.padEnd(16)} ${n}`);
if (crashes.length) {
  console.log(`\n${crashes.length} CRASHES (holes in the verifier):`);
  for (const c of crashes.sort()) console.log(`  ${c}`);
}
if (out) writeFileSync(out, JSON.stringify({ tally, outcomes: Object.fromEntries(outcomes), crashes }, null, 2));
process.exit(crashes.length ? 1 : 0);

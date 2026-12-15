// The "Through a bundler" table of docs/benchmarks.md: `bun bench/bundled.ts <chisel> [rounds]`,
// <chisel> a chisel checkout (its crates/chisel-tsundere built with --release) or the executable.
// bench/typed/<name>.ts with bench/driver.js goes through chisel; its bytecode runs on tsun and
// tsun-dere, its JavaScript on node; then `main` run a second time (warm: nothing left to compile).
// A cell is the best of the rounds (7). The columns as written are bench/compare.ts's. A checksum
// that differs between the engines is an error.
import { mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";

const root = resolve(import.meta.dir, "..");
const [chiselArg, roundsArg] = process.argv.slice(2);
if (!chiselArg) throw new Error("usage: bun bench/bundled.ts <chisel checkout or executable> [rounds]");
const exe = process.platform === "win32" ? ".exe" : "";
const chisel = statSync(chiselArg).isDirectory() ? join(chiselArg, "crates/chisel-tsundere/target/release/chisel" + exe) : chiselArg;
const rounds = Number(roundsArg ?? 7);
const out = join(tmpdir(), "tsun-bundled-" + Bun.hash(root).toString(36));
mkdirSync(out, { recursive: true });
const PRELUDE = "const now = () => performance.now(); const print = console.log; const f64 = (x) => +x; const i32 = (x) => x | 0;\n";
const driver = readFileSync(join(root, "bench/driver.js"), "utf8");
// Main once, untimed, then timed: what a program gets with nothing left to compile.
const warmDriver = "main();\n" + driver;

function bundle(name: string, drv: string, tag: string) {
  const src = readFileSync(join(root, "bench/typed", name + ".ts"), "utf8") + "\n" + drv;
  const req = { files: { "/main.ts": src }, entry: "/main.ts", fuse: true, bytecode: true };
  const r = spawnSync(chisel, [], { input: JSON.stringify(req), encoding: "utf8", maxBuffer: 1 << 28 });
  const j = JSON.parse(r.stdout);
  if (r.status || !j.bytecode || j.diagnostics?.length) throw new Error(`${name}: ${j.error ?? JSON.stringify(j.diagnostics)}`);
  const tsb = join(out, `${name}.${tag}.tsb`);
  writeFileSync(tsb, Buffer.from(j.bytecode, "base64"));
  const js = join(out, `${name}.${tag}.js`);
  writeFileSync(js, PRELUDE + j.code);
  return { tsb, js };
}

const tsun = join(root, "target/release/tsun-dev" + exe);
const dere = join(root, "target/jit/release/tsun-dev" + exe);
const names = ["vecmath", "nbody", "raysphere", "mat4struct"];
type Col = { name: string; exe: string; args: string[] };
const rows: Record<string, Record<string, number[]>> = {};
const sums: Record<string, Record<string, number>> = {};
for (const n of names) {
  const cold = bundle(n, driver, "cold");
  const warm = bundle(n, warmDriver, "warm");
  const cols: Col[] = [
    { name: "tsun, chisel", exe: tsun, args: ["run", cold.tsb] },
    { name: "tsun-dere, chisel", exe: dere, args: ["run", cold.tsb] },
    { name: "v8-jitless, chisel", exe: "node", args: ["--jitless", cold.js] },
    { name: "v8, chisel", exe: "node", args: [cold.js] },
    { name: "tsun, chisel, warm", exe: tsun, args: ["run", warm.tsb] },
    { name: "tsun-dere, chisel, warm", exe: dere, args: ["run", warm.tsb] },
  ];
  rows[n] = {};
  sums[n] = {};
  for (let r = 0; r < rounds; r++) {
    for (const c of cols) {
      const p = spawnSync(c.exe, c.args, { encoding: "utf8" });
      const lines = (p.stdout ?? "").trim().split(/\r?\n/);
      if (p.status !== 0 || lines.length < 2) throw new Error(`${n} / ${c.name}: ${p.stderr}`);
      (rows[n][c.name] ??= []).push(Number(lines[lines.length - 1]));
      sums[n][c.name] = Number(lines[lines.length - 2]);
    }
  }
  console.error(n, "done");
}
const fmt = (x: number) => (x >= 100 ? x.toFixed(0) : x >= 10 ? x.toFixed(1) : x >= 1 ? x.toFixed(2) : x.toFixed(3));
const heads = Object.keys(rows[names[0]]);
console.log("| | " + heads.join(" | ") + " |");
console.log("|---".repeat(heads.length + 1) + "|");
for (const n of names) console.log(`| ${n} | ` + heads.map((h) => fmt(Math.min(...rows[n][h]))).join(" | ") + " |");
for (const n of names) {
  for (const warm of [false, true]) {
    const of = Object.entries(sums[n]).filter(([h]) => h.endsWith("warm") === warm).map(([, s]) => s);
    if (of.some((s) => Math.abs(s - of[0]) > 1e-9 * Math.abs(of[0]))) {
      console.log(`${n}: the checksums differ: ${JSON.stringify(sums[n])}`);
      process.exitCode = 1;
    }
  }
}

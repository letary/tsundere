// The code-size test (docs/jit.md, "Code size"): a program of N small functions, each a body of
// about 32 instructions of field reads and writes of two objects, every one called once a round;
// nanoseconds a call. Compiled code that does not fit the processor's cache runs slower than the
// interpreter, whose handlers and bytecode always fit. Each function is one of its own (no two
// share their code), and its receivers are declared with their classes (`--untyped`: the same
// text with no declaration, as JavaScript), so a declared field's read and write is `GetFieldD` /
// `SetFieldD`.
//
//   bun bench/micro/many.ts [--untyped] [--n 10,500,5000] [--exe <tsun-dev>]... [-- <env>...]
//
// Each exe runs each N three ways: interpreted (`TSUN_DERE=0`), compiled by the default policy,
// and with every function compiled (`TSUN_DERE_ALL=1`); a cell is the best of three runs.

import { mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";

const args = process.argv.slice(2);
const untyped = args.includes("--untyped");
const nAt = args.indexOf("--n");
const ns = nAt >= 0 ? args[nAt + 1].split(",").map(Number) : [10, 500, 5000];
const exes: string[] = [];
args.forEach((a, i) => a === "--exe" && exes.push(args[i + 1]));
if (exes.length === 0) exes.push("target/jit/release/tsun-dev.exe");
const CALLS = 2_000_000;

function program(n: number): string {
  const t = (s: string) => (untyped ? "" : s);
  const out: string[] = [];
  out.push(`class Vec { x${t(": number")} = 1; y${t(": number")} = 2; }`);
  out.push(`class A {`);
  out.push(`  pos${t(": Vec")} = new Vec(); count${t(": number")} = 1; alive${t(": boolean")} = true; label${t(": string")} = "a";`);
  out.push(`  other${t(": A | null")} = null; tag${t(": string")} = "t"; k${t(": number")} = 3;`);
  out.push(`}`);
  out.push(`class B {`);
  out.push(`  name${t(": string")} = "b"; weight${t(": number")} = 2; last${t(": Vec | null")} = null; target${t(": A | null")} = null; open${t(": boolean")} = false;`);
  out.push(`}`);
  for (let i = 0; i < n; i++) {
    out.push(`function f${i}(a${t(": A")}, b${t(": B")})${t(": number")} {`);
    out.push(`  const p = a.pos;`);
    out.push(`  let s = a.count + ${i % 97};`);
    out.push(`  if (a.alive) s = s + b.weight;`);
    out.push(`  a.label = b.name;`);
    out.push(`  b.last = p;`);
    out.push(`  const q = b.target;`);
    out.push(`  if (q !== null && q.alive) s = s + q.k;`);
    out.push(`  if (b.open) a.tag = a.label;`);
    out.push(`  a.other = q;`);
    out.push(`  return s + p.x;`);
    out.push(`}`);
  }
  out.push(`const fns = [${Array.from({ length: n }, (_, i) => `f${i}`).join(", ")}];`);
  out.push(`const a = new A(); const b = new B(); b.target = new A();`);
  out.push(`const rounds = Math.max(3, Math.floor(${CALLS} / ${n}));`);
  out.push(`function round()${t(": number")} { let s = 0; for (let j = 0; j < fns.length; j++) s += fns[j](a, b); return s; }`);
  out.push(`round(); round();`);
  out.push(`const t0 = now(); let sum = 0; for (let r = 0; r < rounds; r++) sum += round();`);
  out.push(`const ms = now() - t0;`);
  out.push(`print((ms * 1e6 / (rounds * fns.length)).toFixed(1), sum);`);
  return out.join("\n") + "\n";
}

const dir = join(tmpdir(), "tsun-many");
mkdirSync(dir, { recursive: true });
const modes: [string, Record<string, string>][] = [
  ["interpreted", { TSUN_DERE: "0" }],
  ["compiled", {}],
  ["all compiled", { TSUN_DERE_ALL: "1" }],
];
console.log(`${untyped ? "untyped" : "declared"} receivers, ns a call`);
for (const exe of exes) {
  console.log(exe);
  console.log(["functions", ...modes.map((m) => m[0])].map((c) => c.padStart(13)).join(""));
  for (const n of ns) {
    const file = join(dir, `many-${untyped ? "u" : "d"}-${n}.${untyped ? "js" : "ts"}`);
    writeFileSync(file, program(n));
    const cells = [String(n)];
    for (const [, env] of modes) {
      let best = Infinity;
      let sum = "";
      for (let r = 0; r < 3; r++) {
        const p = spawnSync(exe, ["run", file], { env: { ...process.env, ...env }, encoding: "utf8" });
        if (p.status !== 0) throw new Error(p.stderr);
        const [ns, s] = p.stdout.trim().split(" ");
        best = Math.min(best, Number(ns));
        sum = s;
      }
      cells.push(best.toFixed(1));
      void sum;
    }
    console.log(cells.map((c) => c.padStart(13)).join(""));
  }
}

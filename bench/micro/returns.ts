// Micro benchmarks of a call and its return by the size of the callee's frame: typed functions
// (their locals `f64`) of 4, 8, 16 and 32 registers, with 0, 1 or 2 registers that hold an object
// (a parameter), called from a typed loop (`CallT`); a return releases what the frame's registers
// hold (interp/calls.rs, `op_ret`). Not one of bench/run.ts's programs (it prints a table of its
// own): `tsun-dev run bench/micro/returns.ts` (`TSUN_DERE=0` on the `dere` build), or node with
// `--experimental-strip-types` for V8's numbers.
//
// Each case is a function of its own run `ROUNDS` times; a row is the best round in nanoseconds
// per call, and the same minus the base row (the loop alone).

type f64 = number;
interface V {
  v: f64;
}

const now_ = typeof now === "function" ? now : () => performance.now();
const print_ = typeof print === "function" ? print : console.log;
const ROUNDS = 9;
const N: f64 = 4000000;

// The functions, each with its own frame size: the locals in a branch not taken, so that the
// body is short and the frame is what the return releases (generated, one line each).
function t4(x: f64): f64 { if (x < -1) { const a0: f64 = x + 1; const a1: f64 = a0 * 0.5; return a1; } return x; }
function o4(o: V, x: f64): f64 { if (x < -1) {  return x; } return x + o.v; }
function p4(o: V, q: V, x: f64): f64 { if (x < -1) {  return x; } return x + o.v + q.v; }
function t8(x: f64): f64 { if (x < -1) { const a0: f64 = x + 1; const a1: f64 = a0 * 0.5; const a2: f64 = a1 - 0.25; const a3: f64 = a2 * 1.5; const a4: f64 = a3 + 1; const a5: f64 = a4 * 0.5; return a5; } return x; }
function o8(o: V, x: f64): f64 { if (x < -1) { const a0: f64 = x + 1; const a1: f64 = a0 * 0.5; const a2: f64 = a1 - 0.25; const a3: f64 = a2 * 1.5; return a3; } return x + o.v; }
function p8(o: V, q: V, x: f64): f64 { if (x < -1) { const a0: f64 = x + 1; const a1: f64 = a0 * 0.5; return a1; } return x + o.v + q.v; }
function t16(x: f64): f64 { if (x < -1) { const a0: f64 = x + 1; const a1: f64 = a0 * 0.5; const a2: f64 = a1 - 0.25; const a3: f64 = a2 * 1.5; const a4: f64 = a3 + 1; const a5: f64 = a4 * 0.5; const a6: f64 = a5 - 0.25; const a7: f64 = a6 * 1.5; const a8: f64 = a7 + 1; const a9: f64 = a8 * 0.5; const a10: f64 = a9 - 0.25; const a11: f64 = a10 * 1.5; const a12: f64 = a11 + 1; const a13: f64 = a12 * 0.5; return a13; } return x; }
function o16(o: V, x: f64): f64 { if (x < -1) { const a0: f64 = x + 1; const a1: f64 = a0 * 0.5; const a2: f64 = a1 - 0.25; const a3: f64 = a2 * 1.5; const a4: f64 = a3 + 1; const a5: f64 = a4 * 0.5; const a6: f64 = a5 - 0.25; const a7: f64 = a6 * 1.5; const a8: f64 = a7 + 1; const a9: f64 = a8 * 0.5; const a10: f64 = a9 - 0.25; const a11: f64 = a10 * 1.5; return a11; } return x + o.v; }
function p16(o: V, q: V, x: f64): f64 { if (x < -1) { const a0: f64 = x + 1; const a1: f64 = a0 * 0.5; const a2: f64 = a1 - 0.25; const a3: f64 = a2 * 1.5; const a4: f64 = a3 + 1; const a5: f64 = a4 * 0.5; const a6: f64 = a5 - 0.25; const a7: f64 = a6 * 1.5; const a8: f64 = a7 + 1; const a9: f64 = a8 * 0.5; return a9; } return x + o.v + q.v; }
function t32(x: f64): f64 { if (x < -1) { const a0: f64 = x + 1; const a1: f64 = a0 * 0.5; const a2: f64 = a1 - 0.25; const a3: f64 = a2 * 1.5; const a4: f64 = a3 + 1; const a5: f64 = a4 * 0.5; const a6: f64 = a5 - 0.25; const a7: f64 = a6 * 1.5; const a8: f64 = a7 + 1; const a9: f64 = a8 * 0.5; const a10: f64 = a9 - 0.25; const a11: f64 = a10 * 1.5; const a12: f64 = a11 + 1; const a13: f64 = a12 * 0.5; const a14: f64 = a13 - 0.25; const a15: f64 = a14 * 1.5; const a16: f64 = a15 + 1; const a17: f64 = a16 * 0.5; const a18: f64 = a17 - 0.25; const a19: f64 = a18 * 1.5; const a20: f64 = a19 + 1; const a21: f64 = a20 * 0.5; const a22: f64 = a21 - 0.25; const a23: f64 = a22 * 1.5; const a24: f64 = a23 + 1; const a25: f64 = a24 * 0.5; const a26: f64 = a25 - 0.25; const a27: f64 = a26 * 1.5; const a28: f64 = a27 + 1; const a29: f64 = a28 * 0.5; return a29; } return x; }
function o32(o: V, x: f64): f64 { if (x < -1) { const a0: f64 = x + 1; const a1: f64 = a0 * 0.5; const a2: f64 = a1 - 0.25; const a3: f64 = a2 * 1.5; const a4: f64 = a3 + 1; const a5: f64 = a4 * 0.5; const a6: f64 = a5 - 0.25; const a7: f64 = a6 * 1.5; const a8: f64 = a7 + 1; const a9: f64 = a8 * 0.5; const a10: f64 = a9 - 0.25; const a11: f64 = a10 * 1.5; const a12: f64 = a11 + 1; const a13: f64 = a12 * 0.5; const a14: f64 = a13 - 0.25; const a15: f64 = a14 * 1.5; const a16: f64 = a15 + 1; const a17: f64 = a16 * 0.5; const a18: f64 = a17 - 0.25; const a19: f64 = a18 * 1.5; const a20: f64 = a19 + 1; const a21: f64 = a20 * 0.5; const a22: f64 = a21 - 0.25; const a23: f64 = a22 * 1.5; const a24: f64 = a23 + 1; const a25: f64 = a24 * 0.5; const a26: f64 = a25 - 0.25; const a27: f64 = a26 * 1.5; return a27; } return x + o.v; }
function p32(o: V, q: V, x: f64): f64 { if (x < -1) { const a0: f64 = x + 1; const a1: f64 = a0 * 0.5; const a2: f64 = a1 - 0.25; const a3: f64 = a2 * 1.5; const a4: f64 = a3 + 1; const a5: f64 = a4 * 0.5; const a6: f64 = a5 - 0.25; const a7: f64 = a6 * 1.5; const a8: f64 = a7 + 1; const a9: f64 = a8 * 0.5; const a10: f64 = a9 - 0.25; const a11: f64 = a10 * 1.5; const a12: f64 = a11 + 1; const a13: f64 = a12 * 0.5; const a14: f64 = a13 - 0.25; const a15: f64 = a14 * 1.5; const a16: f64 = a15 + 1; const a17: f64 = a16 * 0.5; const a18: f64 = a17 - 0.25; const a19: f64 = a18 * 1.5; const a20: f64 = a19 + 1; const a21: f64 = a20 * 0.5; const a22: f64 = a21 - 0.25; const a23: f64 = a22 * 1.5; const a24: f64 = a23 + 1; const a25: f64 = a24 * 0.5; return a25; } return x + o.v + q.v; }

// The base: the loop alone.
function base(o: V, n: f64): f64 {
  let s: f64 = 0;
  for (let x: f64 = 0; x < n; x += 1) s += x;
  return s;
}

function call_t4(o: V, n: f64): f64 {
  let s: f64 = 0;
  for (let x: f64 = 0; x < n; x += 1) s += t4(x);
  return s;
}
function call_o4(o: V, n: f64): f64 {
  let s: f64 = 0;
  for (let x: f64 = 0; x < n; x += 1) s += o4(o, x);
  return s;
}
function call_p4(o: V, n: f64): f64 {
  let s: f64 = 0;
  for (let x: f64 = 0; x < n; x += 1) s += p4(o, o, x);
  return s;
}
function call_t8(o: V, n: f64): f64 {
  let s: f64 = 0;
  for (let x: f64 = 0; x < n; x += 1) s += t8(x);
  return s;
}
function call_o8(o: V, n: f64): f64 {
  let s: f64 = 0;
  for (let x: f64 = 0; x < n; x += 1) s += o8(o, x);
  return s;
}
function call_p8(o: V, n: f64): f64 {
  let s: f64 = 0;
  for (let x: f64 = 0; x < n; x += 1) s += p8(o, o, x);
  return s;
}
function call_t16(o: V, n: f64): f64 {
  let s: f64 = 0;
  for (let x: f64 = 0; x < n; x += 1) s += t16(x);
  return s;
}
function call_o16(o: V, n: f64): f64 {
  let s: f64 = 0;
  for (let x: f64 = 0; x < n; x += 1) s += o16(o, x);
  return s;
}
function call_p16(o: V, n: f64): f64 {
  let s: f64 = 0;
  for (let x: f64 = 0; x < n; x += 1) s += p16(o, o, x);
  return s;
}
function call_t32(o: V, n: f64): f64 {
  let s: f64 = 0;
  for (let x: f64 = 0; x < n; x += 1) s += t32(x);
  return s;
}
function call_o32(o: V, n: f64): f64 {
  let s: f64 = 0;
  for (let x: f64 = 0; x < n; x += 1) s += o32(o, x);
  return s;
}
function call_p32(o: V, n: f64): f64 {
  let s: f64 = 0;
  for (let x: f64 = 0; x < n; x += 1) s += p32(o, o, x);
  return s;
}

const rows: [string, number, number][] = [];
function row(name: string, f: () => number) {
  let t = Infinity;
  let sum = 0;
  for (let r = 0; r < ROUNDS; r++) {
    const t0 = now_();
    sum += f();
    t = Math.min(t, now_() - t0);
  }
  rows.push([name, (t * 1e6) / N, sum]);
}

const arg: V = { v: 0.5 };
row("base", () => base(arg, N));
row("4 registers, 0 objects", () => call_t4(arg, N));
row("4 registers, 1 object", () => call_o4(arg, N));
row("4 registers, 2 objects", () => call_p4(arg, N));
row("8 registers, 0 objects", () => call_t8(arg, N));
row("8 registers, 1 object", () => call_o8(arg, N));
row("8 registers, 2 objects", () => call_p8(arg, N));
row("16 registers, 0 objects", () => call_t16(arg, N));
row("16 registers, 1 object", () => call_o16(arg, N));
row("16 registers, 2 objects", () => call_p16(arg, N));
row("32 registers, 0 objects", () => call_t32(arg, N));
row("32 registers, 1 object", () => call_o32(arg, N));
row("32 registers, 2 objects", () => call_p32(arg, N));

const pad = (s: string, n: number) => (s + " ".repeat(n)).slice(0, n);
const num = (x: number) => (x < 100 ? x.toFixed(2) : x.toFixed(0)).padStart(7);
print_(pad("ns per call", 40) + "    all   - base");
let check = 0;
for (const [name, ns, sum] of rows) {
  print_(pad(name, 40) + num(ns) + (name !== "base" ? num(ns - rows[0][1]) : ""));
  check += sum;
}
print_("checksum " + check);

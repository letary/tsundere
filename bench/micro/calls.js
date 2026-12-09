// Micro benchmarks of calls and of what a call makes: a call of a native function (`CallH`: a
// `Math` function `MathF` does not cover, `push`, `Map.prototype.get`, a string method, ...), a
// call and the return of a small JS function, closures with 0, 1, 3 captured variables, `new` of
// a small class (`NewSelf`), a function whose variable a closure captures, the closure made in
// one call of many (`NewCell` at its entry), and an iterator's step (`IterNext`) over an array, a
// string, a set, a map and a generator. Not one of bench/run.ts's programs (it prints a table of
// its own): `tsun-dev run bench/micro/calls.js` (`TSUN_DERE=0` on the `dere` build), or `node
// bench/micro/calls.js [filter]` for V8's numbers (`--jitless` for its interpreter).
//
// Each case is a function of its own run `ROUNDS` times; a row is the best round in nanoseconds
// per operation, and the same minus the row named as its base.

const now_ = typeof now === "function" ? now : () => performance.now();
const print_ = typeof print === "function" ? print : console.log;
const filter = typeof FILTER === "string" ? FILTER : typeof process !== "undefined" ? process.argv[2] : undefined;
const ROUNDS = 9;
const N = 2000000;

function best(f, arg, n) {
  let t = Infinity;
  let sum = 0;
  for (let r = 0; r < ROUNDS; r++) {
    const t0 = now_();
    sum += f(arg, n);
    t = Math.min(t, now_() - t0);
  }
  return [(t * 1e6) / n, sum];
}

function base(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += i & 7;
  return s;
}

// Natives (`CallH`).
function mathRandom(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += Math.random() < 2 ? i & 7 : 0;
  return s;
}
function mathMin3(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += Math.min(i & 7, 9, 10);
  return s;
}
function mathImul(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += Math.imul(i & 7, 1);
  return s;
}
function arrayPushPop(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    a.push(i & 7);
    s += a.pop();
  }
  return s;
}
function arrayIsArray(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += Array.isArray(a) ? i & 7 : 0;
  return s;
}
function mapGet(m, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += m.get(i & 7);
  return s;
}
function strIndexOf(str, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += str.indexOf("d") + (i & 7);
  return s;
}
function strSlice(str, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += str.slice(1, 3).length + (i & 7);
  return s;
}
function fromCharCode(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += String.fromCharCode(97 + (i & 7)).length + (i & 7);
  return s;
}
function objectKeys(o, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += Object.keys(o).length + (i & 7);
  return s;
}

// JS calls and returns.
function leaf(x) {
  return x;
}
function leafObject(o) {
  return o;
}
function callLeaf(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += leaf(i & 7);
  return s;
}
function callLeafObject(o, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += leafObject(o).v + (i & 7);
  return s;
}

// Closures.
function closure0(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const f = () => 1;
    s += (i & 7) + (f !== undefined ? 0 : 1);
  }
  return s;
}
function closure1(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const k = i & 7;
    const f = () => k;
    s += k + (f !== undefined ? 0 : 1);
  }
  return s;
}
function closure3(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const k = i & 7, l = 1, m = 2;
    const f = () => k + l + m;
    s += k + (f !== undefined ? 0 : 1);
  }
  return s;
}

// `new` of small classes.
class V1 {
  constructor(x) {
    this.x = x;
  }
}
class V3 {
  constructor(x, y, z) {
    this.x = x;
    this.y = y;
    this.z = z;
  }
}
class Empty {}
function new1(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += new V1(i & 7).x;
  return s;
}
function new3(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += new V3(i & 7, 1, 2).x;
  return s;
}
function newEmpty(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += (new Empty() !== undefined ? i & 7 : 0);
  return s;
}
// An object literal made and dropped: the allocation and the free.
function literal3(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += { x: i & 7, y: 1, z: 2 }.x;
  return s;
}

// Variables captured by a closure that is made in one call of 1024 (`NewCell` at the function's
// entry in every call, each use of the variable through it): one variable used once, three, and
// one used in a loop; each beside the same function with the variables in plain registers.
function oneCaptured(a, rare) {
  const k = a;
  if (rare) a = () => k;
  return 1;
}
function onePlain(a, rare) {
  const k = a;
  if (rare) a = k;
  return 1;
}
function threeCaptured(a, rare) {
  const k = a, l = 1, m = 2;
  if (rare) a = () => k + l + m;
  return 1;
}
function threePlain(a, rare) {
  const k = a, l = 1, m = 2;
  if (rare) a = k + l + m;
  return 1;
}
function sumCaptured(a, rare) {
  let total = 0;
  for (let j = 0; j < 4; j++) total += a[j];
  if (rare) a.forEach((v) => (total += v));
  return total;
}
function sumPlain(a, rare) {
  let total = 0;
  for (let j = 0; j < 4; j++) total += a[j];
  if (rare) for (let j = 0; j < a.length; j++) total += a[j];
  return total;
}
function callRare(f, n, a) {
  let s = 0;
  for (let i = 0; i < n; i++) s += f(a, (i & 1023) === 0);
  return s;
}
function callOneCaptured(a, n) {
  return callRare(oneCaptured, n, a);
}
function callOnePlain(a, n) {
  return callRare(onePlain, n, a);
}
function callThreeCaptured(a, n) {
  return callRare(threeCaptured, n, a);
}
function callThreePlain(a, n) {
  return callRare(threePlain, n, a);
}
function callSumCaptured(a, n) {
  return callRare(sumCaptured, n, a);
}
function callSumPlain(a, n) {
  return callRare(sumPlain, n, a);
}

// `IterNext`: a whole loop over 16 elements per operation.
function* gen16() {
  for (let i = 0; i < 16; i++) yield i;
}
function ofArray(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) for (const v of a) s += v;
  return s;
}
function ofString(str, n) {
  let s = 0;
  for (let i = 0; i < n; i++) for (const c of str) s += c.length;
  return s;
}
function ofSet(st, n) {
  let s = 0;
  for (let i = 0; i < n; i++) for (const v of st) s += v;
  return s;
}
function ofMapValues(m, n) {
  let s = 0;
  for (let i = 0; i < n; i++) for (const v of m.values()) s += v;
  return s;
}
function ofGenerator(x, n) {
  let s = 0;
  for (let i = 0; i < n; i++) for (const v of gen16()) s += v;
  return s;
}
function indexLoop(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) for (let j = 0; j < a.length; j++) s += a[j];
  return s;
}

const rows = [];
function row(name, f, arg, base, n = N) {
  if (filter && !name.includes(filter)) return;
  const [ns, sum] = best(f, arg, n);
  rows.push([name, ns, base, sum]);
}

const m8 = new Map();
for (let i = 0; i < 8; i++) m8.set(i, i);
const o8 = {};
for (let i = 0; i < 8; i++) o8["k" + i] = i;
const a16 = Array.from({ length: 16 }, (_, i) => i);
const s16 = new Set(a16);
const m16 = new Map(a16.map((v) => [v, v]));

row("base", base, 0);
row("Math.random()", mathRandom, 0, "base");
row("Math.min(a, b, c)", mathMin3, 0, "base");
row("Math.imul(a, b)", mathImul, 0, "base");
row("a.push(v) + a.pop()", arrayPushPop, [], "base");
row("Array.isArray(a)", arrayIsArray, [], "base");
row("map.get(k)", mapGet, m8, "base");
row("s.indexOf(\"d\")", strIndexOf, "abcdefgh", "base");
row("s.slice(1, 3)", strSlice, "abcdefgh", "base");
row("String.fromCharCode(c)", fromCharCode, 0, "base");
row("Object.keys(o) (8 keys)", objectKeys, o8, "base", N / 4);
row("call f(x) { return x }", callLeaf, 0, "base");
row("call f(o) { return o }, o.v", callLeafObject, { v: 1 }, "base");
row("closure, 0 captured", closure0, 0, "base");
row("closure, 1 captured", closure1, 0, "base");
row("closure, 3 captured", closure3, 0, "base");
row("new V1(x)", new1, 0, "base");
row("new V3(x, y, z)", new3, 0, "base");
row("new Empty()", newEmpty, 0, "base");
row("{ x, y, z } made and dropped", literal3, 0, "base");
row("call, 1 variable in a register", callOnePlain, [1, 2, 3, 4], "base");
row("call, 1 variable captured, rarely", callOneCaptured, [1, 2, 3, 4], "call, 1 variable in a register");
row("call, 3 variables in registers", callThreePlain, [1, 2, 3, 4], "base");
row("call, 3 variables captured, rarely", callThreeCaptured, [1, 2, 3, 4], "call, 3 variables in registers");
row("call, a sum in a register", callSumPlain, [1, 2, 3, 4], "base");
row("call, a sum captured, rarely", callSumCaptured, [1, 2, 3, 4], "call, a sum in a register");
row("for of array (16)", ofArray, a16, "base", N / 16);
row("for j < a.length (16)", indexLoop, a16, "base", N / 16);
row("for of string (16)", ofString, "abcdefghijklmnop", "base", N / 16);
row("for of set (16)", ofSet, s16, "base", N / 16);
row("for of map.values() (16)", ofMapValues, m16, "base", N / 16);
row("for of generator (16)", ofGenerator, 0, "base", N / 16);

const pad = (s, n) => (s + " ".repeat(n)).slice(0, n);
const num = (x) => (x < 100 ? x.toFixed(2) : x.toFixed(0)).padStart(7);
const byName = new Map(rows.map((r) => [r[0], r[1]]));
print_(pad("ns per operation", 40) + "    all   - base");
let check = 0;
for (const [name, ns, b, sum] of rows) {
  const d = b !== undefined && byName.has(b) ? num(ns - byName.get(b)) : "";
  print_(pad(name, 40) + num(ns) + d);
  check += sum;
}
print_("checksum " + check);

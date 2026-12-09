// Micro benchmarks of named reads (`x.name`) by the form their site takes: a site of one shape
// (`GetPropOwn`, `GetPropExtra`), a site that has seen several (`GetPropPoly`: 2, 3, 4, 8 shapes,
// the property own or up the chain; and 59 sites of 4 shapes each, 236 pairs of a shape and a
// name, read one after another, then the same with 256 KB copied between two passes, which takes
// the shared cache out of the CPU's nearest cache as a program's other work does), an inherited
// getter (`GetPropGetter`: `return this._x` and a getter that computes), a method read off a
// primitive (`GetPropProto` for the primitive's prototype), and the reads no shape proves, which
// stay `GetProp` (a string's or a typed array's `length`, an own accessor, a dictionary object,
// a plain object's missing `length`, a function's `length`). Not one of bench/run.ts's programs
// (it prints a table of its own): `tsun-dev run bench/micro/props.js` (`TSUN_DERE=0` on the
// `dere` build), or `node bench/micro/props.js [filter]` for V8's numbers (`--jitless` for its
// interpreter).
//
// Each case is a function of its own (its sites see what the case gives them) run `ROUNDS` times;
// a row is the best round in nanoseconds per read, and the same minus the row named as its base.

const now_ = typeof now === "function" ? now : () => performance.now();
const print_ = typeof print === "function" ? print : console.log;
const filter = typeof FILTER === "string" ? FILTER : typeof process !== "undefined" ? process.argv[2] : undefined;
const ROUNDS = 9;
const N = 4000000;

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

// The base: the loop, the receiver read from an array of 8, and a test of what was read.
function base(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = xs[i & 7];
    if (x !== undefined) s++;
  }
  return s;
}
// One function per case, each with its own read site (a site's cache is its function's: two
// cases sharing a function would share it).
function ownOne(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].v;
    if (v !== undefined) s++;
  }
  return s;
}

function ownTwo(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].v;
    if (v !== undefined) s++;
  }
  return s;
}

function ownThree(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].v;
    if (v !== undefined) s++;
  }
  return s;
}

function ownFour(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].v;
    if (v !== undefined) s++;
  }
  return s;
}

function ownEight(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].v;
    if (v !== undefined) s++;
  }
  return s;
}

function protoOne(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].m;
    if (v !== undefined) s++;
  }
  return s;
}

function protoTwo(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].m;
    if (v !== undefined) s++;
  }
  return s;
}

function protoEight(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].m;
    if (v !== undefined) s++;
  }
  return s;
}

function extra(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].k3;
    if (v !== undefined) s++;
  }
  return s;
}

function getter(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].x;
    if (v !== undefined) s++;
  }
  return s;
}

function getterTwo(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].x;
    if (v !== undefined) s++;
  }
  return s;
}

function getterCalc(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].g;
    if (v !== undefined) s++;
  }
  return s;
}

function ownGetter(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].x;
    if (v !== undefined) s++;
  }
  return s;
}

function strLength(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].length;
    if (v !== undefined) s++;
  }
  return s;
}

function typedLength(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].length;
    if (v !== undefined) s++;
  }
  return s;
}

function arrLength(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].length;
    if (v !== undefined) s++;
  }
  return s;
}

function mixTyped(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].length;
    if (v !== undefined) s++;
  }
  return s;
}

function mixStr(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].length;
    if (v !== undefined) s++;
  }
  return s;
}

function objLength(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].length;
    if (v === undefined) s++;
  }
  return s;
}

function fnLength(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].length;
    if (v !== undefined) s++;
  }
  return s;
}

function fnName(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].name;
    if (v !== undefined) s++;
  }
  return s;
}

function strMethod(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].indexOf;
    if (v !== undefined) s++;
  }
  return s;
}

function numMethod(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].toFixed;
    if (v !== undefined) s++;
  }
  return s;
}

function missing(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].nothing;
    if (v === undefined) s++;
  }
  return s;
}

function dictRead(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].k70;
    if (v !== undefined) s++;
  }
  return s;
}

function staticGetter(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = xs[i & 7].s;
    if (v !== undefined) s++;
  }
  return s;
}

// 59 sites, each of its own name, each seeing the 4 shapes of `wide`; a pass reads 236 times.
// `wideEvicted` copies 256 KB after each pass (a native's copy: every cache line of both arrays),
// so each pass finds the shared cache's entries out of the CPU's nearest cache, as a program's
// other work leaves them; `evictOnly` is that alone, the base of the evicted row.
function widePass(xs) {
  let s = 0;
  for (let j = 0; j < 4; j++) {
    const o = xs[j];
    s += o.a0 + o.a1 + o.a2 + o.a3 + o.a4 + o.a5 + o.a6 + o.a7 + o.a8 + o.a9 + o.a10 + o.a11 + o.a12 + o.a13 + o.a14 + o.a15 + o.a16 + o.a17 + o.a18 + o.a19 + o.a20 + o.a21 + o.a22 + o.a23 + o.a24 + o.a25 + o.a26 + o.a27 + o.a28 + o.a29 + o.a30 + o.a31 + o.a32 + o.a33 + o.a34 + o.a35 + o.a36 + o.a37 + o.a38 + o.a39 + o.a40 + o.a41 + o.a42 + o.a43 + o.a44 + o.a45 + o.a46 + o.a47 + o.a48 + o.a49 + o.a50 + o.a51 + o.a52 + o.a53 + o.a54 + o.a55 + o.a56 + o.a57 + o.a58;
  }
  return s;
}
function wideHot(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i += 236) s += widePass(xs);
  return s;
}
const evictFrom = new Float64Array(1 << 14);
const evictTo = new Float64Array(1 << 14);
function evict() {
  evictTo.set(evictFrom);
  return 0;
}
function wideEvicted(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i += 236) {
    s += widePass(xs);
    s += evict();
  }
  return s;
}
function evictOnly(xs, n) {
  let s = 0;
  for (let i = 0; i < n; i += 236) {
    s += xs.length;
    s += evict();
  }
  return s;
}
// 4 shapes of 60 properties each: a key of its own first, then a0 ... a58 (inline slots).
function wide() {
  const xs = [];
  for (let k = 0; k < 4; k++) {
    const o = {};
    o["k" + k] = k;
    for (let j = 0; j < 59; j++) o["a" + j] = j;
    xs.push(o);
  }
  return xs;
}

// Objects of k shapes: { v, a0 } ... with `v` first (own, inline) or on the prototype.
function shapes(k) {
  const xs = [];
  for (let i = 0; i < 8; i++) {
    const o = { v: i };
    o["p" + (i % k)] = 1;
    xs.push(o);
  }
  return xs;
}
function protoShapes(k) {
  class Base {
    m() {
      return 1;
    }
  }
  const classes = [];
  for (let j = 0; j < k; j++) classes.push(class extends Base {});
  const xs = [];
  for (let i = 0; i < 8; i++) xs.push(new classes[i % k]());
  return xs;
}
// Instances whose `x` is a getter of their class's prototype: `return this._x`, and one that
// computes.
class P {
  constructor(i) {
    this._x = i;
  }
  get x() {
    return this._x;
  }
  get g() {
    return this._x * 2 + 1;
  }
}
// Subclasses: the getter's own read of `this._x` sees several shapes.
const subs = [class extends P {}, class extends P { constructor(i) { super(i); this.q = 1; } }];

const rows = [];
function row(name, f, arg, base = "base", n = N) {
  if (filter && !name.includes(filter)) return;
  const [ns, sum] = best(f, arg, n);
  rows.push([name, ns, base, sum]);
}

const big = {};
for (let i = 0; i < 40; i++) big["k" + i] = i;
const dict = {};
for (let i = 0; i < 70; i++) dict["k" + i] = i;
class S {
  static get s() {
    return 1;
  }
}

row("base", base, Array(8).fill(1));
row("own, one shape", ownOne, shapes(1));
row("own, 2 shapes (poly)", ownTwo, shapes(2));
row("own, 3 shapes (poly)", ownThree, shapes(3));
row("own, 4 shapes (poly)", ownFour, shapes(4));
row("own, 8 shapes (poly)", ownEight, shapes(8));
row("59 sites x 4 shapes, hot", wideHot, wide());
row("256 KB copied per 236 reads", evictOnly, wide(), undefined, N / 4);
row("59 sites x 4 shapes, evicted", wideEvicted, wide(), "256 KB copied per 236 reads", N / 4);
row("method on the prototype, one shape", protoOne, protoShapes(1));
row("method on the prototype, 2 shapes", protoTwo, protoShapes(2));
row("method on the prototype, 8 shapes", protoEight, protoShapes(8));
row("own, overflow slot (extra)", extra, Array(8).fill(big));
row("getter: return this._x", getter, Array.from({ length: 8 }, (_, i) => new P(i)));
row("getter: return this._x, 2 classes", getterTwo, Array.from({ length: 8 }, (_, i) => new subs[i & 1](i)));
row("getter: this._x * 2 + 1", getterCalc, Array.from({ length: 8 }, (_, i) => new P(i)));
row("own getter (literal)", ownGetter, Array.from({ length: 8 }, (_, i) => ({ get x() { return i; } })));
row("string length", strLength, Array.from({ length: 8 }, (_, i) => "s".repeat(i + 1)));
row("Float32Array length", typedLength, Array.from({ length: 8 }, (_, i) => new Float32Array(i + 1)));
row("array length", arrLength, Array.from({ length: 8 }, (_, i) => Array(i + 1).fill(0)));
row("length, arrays and typed arrays", mixTyped, Array.from({ length: 8 }, (_, i) => (i & 1 ? new Float32Array(i + 1) : Array(i + 1).fill(0))));
row("length, arrays and strings", mixStr, Array.from({ length: 8 }, (_, i) => (i & 1 ? "s".repeat(i + 1) : Array(i + 1).fill(0))));
row("length of a plain object (missing)", objLength, Array.from({ length: 8 }, (_, i) => ({ i })));
row("function length", fnLength, Array.from({ length: 8 }, () => function (a, b) {}));
row("function name", fnName, Array.from({ length: 8 }, () => function named() {}));
row("string method (s.indexOf)", strMethod, Array.from({ length: 8 }, (_, i) => "s".repeat(i + 1)));
row("number method (n.toFixed)", numMethod, Array.from({ length: 8 }, (_, i) => i + 0.5));
row("missing, one shape", missing, shapes(1));
row("dictionary object", dictRead, Array(8).fill(dict));
row("static getter (own, of a class)", staticGetter, Array(8).fill(S));

const pad = (s, n) => (s + " ".repeat(n)).slice(0, n);
const num = (x) => (x < 100 ? x.toFixed(2) : x.toFixed(0)).padStart(7);
const byName = new Map(rows.map((r) => [r[0], r[1]]));
print_(pad("ns per read", 40) + "    all   - base");
let check = 0;
for (const [name, ns, b, sum] of rows) {
  const d = byName.has(b) && name !== b ? num(ns - byName.get(b)) : "";
  print_(pad(name, 40) + num(ns) + d);
  check += sum;
}
print_("checksum " + check);

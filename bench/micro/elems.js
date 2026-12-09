// Micro benchmarks of `GetElem` (`x[k]` with a key in a register) by the kind of the key, in the
// forms real code makes it: an int32 into an array without holes (the fast path), a double that is
// an integer (one that came from `/`, from a Float32Array, from a counter that was a double once),
// a string key into an object (interned, made at run time, an index's text), and a few others;
// then `SetElem` with an int32 and a double key. Not one of bench/run.ts's programs (it prints a
// table of its own): `tsun-dev run bench/micro/elems.js` (`TSUN_DERE=0` on the `dere` build), or
// `node bench/micro/elems.js [filter]` for V8's numbers (`--jitless` for its interpreter).
//
// Each case is a function of its own (its sites see one kind of value) run `ROUNDS` times; a row is
// the best round in nanoseconds per read (or store), and the same minus the row named as its base:
// the same loop with the read replaced by what it is given.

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

// The bases: the loop and the key, with the key itself added where the element would be.
function baseInt(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += i & 63;
  return s;
}
function baseHalf(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += (i & 63) * 2 / 2;
  return s;
}
function baseKeyArray(ks, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const k = ks[i & 7];
    if (k !== undefined) s++;
  }
  return s;
}
function baseDoubleCounter(a, n) {
  let s = 0;
  let j = 0.5;
  for (let i = 0; i < n; i++) {
    j += 1;
    if (j >= 63.5) j = 0.5;
    s += j;
  }
  return s;
}

// int32 keys: the fast path.
function intKey(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += a[i & 63];
  return s;
}
function intKeyObjects(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const o = a[i & 63];
    if (o !== undefined) s++;
  }
  return s;
}
function intKeyTyped(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += a[i & 63];
  return s;
}
// A double that is an integer: `(i & 63) * 2 / 2` is a double (`/` always gives one).
function halfKey(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += a[(i & 63) * 2 / 2];
  return s;
}
function halfKeyTyped(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += a[(i & 63) * 2 / 2];
  return s;
}
// An index read from a Float32Array: a double.
function floatIndex([a, idx], n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += a[idx[i & 63]];
  return s;
}
function floatIndexBase([a, idx], n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += idx[i & 63];
  return s;
}
// A counter that is a double (it started from one): `j - 0.5` is an integer, as a double.
function doubleCounter(a, n) {
  let s = 0;
  let j = 0.5;
  for (let i = 0; i < n; i++) {
    j += 1;
    if (j >= 63.5) j = 0.5;
    s += a[j - 0.5];
  }
  return s;
}
// A double that is no integer: the property named "1.5", which nothing has.
function fractionKey(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    if (a[(i & 63) + 0.5] === undefined) s++;
  }
  return s;
}

// String keys into objects.
function stringKey([o, ks], n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = o[ks[i & 7]];
    if (v !== undefined) s += v;
  }
  return s;
}
// An index's text into an array: the element.
function indexText([a, ks], n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = a[ks[i & 7]];
    if (v !== undefined) s += v;
  }
  return s;
}
// `length` by a computed key.
function lengthKey([a, ks], n) {
  let s = 0;
  for (let i = 0; i < n; i++) s += a[ks[i & 7]];
  return s;
}
// A symbol key.
function symbolKey([o, ks], n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const v = o[ks[i & 7]];
    if (v !== undefined) s += v;
  }
  return s;
}

// Stores (`SetElem`), with the key the same kinds.
function storeInt(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    a[i & 63] = i;
    s += i & 63;
  }
  return s;
}
function storeHalf(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const k = (i & 63) * 2 / 2;
    a[k] = i;
    s += k;
  }
  return s;
}
function storeHalfTyped(a, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const k = (i & 63) * 2 / 2;
    a[k] = i;
    s += k;
  }
  return s;
}

const rows = [];
function row(name, f, arg, base) {
  if (filter && !name.includes(filter)) return;
  const [ns, sum] = best(f, arg, N);
  rows.push([name, ns, base, sum]);
}

const ints = Array.from({ length: 64 }, (_, i) => i);
const objs = Array.from({ length: 64 }, (_, i) => ({ i }));
const f32 = new Float32Array(64).map((_, i) => i);
const idx = new Float32Array(64).map((_, i) => (i * 7) & 63);
const names = ["alpha", "beta", "gamma", "delta", "x", "y", "z", "w"];
const obj = {};
for (let i = 0; i < names.length; i++) obj[names[i]] = i;
// The same texts made at run time: other cells than the atoms'.
const madeNames = names.map((s) => (s + "!").slice(0, s.length));
const indexTexts = Array.from({ length: 8 }, (_, i) => String(i * 3));
const syms = Array.from({ length: 8 }, (_, i) => Symbol("s" + i));
const symObj = {};
for (let i = 0; i < syms.length; i++) symObj[syms[i]] = i;

row("base: int key", baseInt, ints);
row("base: (i & 63) * 2 / 2", baseHalf, ints);
row("base: key from an array", baseKeyArray, names);
row("base: double counter", baseDoubleCounter, ints);
row("base: f32 index", floatIndexBase, [ints, idx]);
row("array, int key", intKey, ints, "base: int key");
row("array of objects, int key", intKeyObjects, objs, "base: int key");
row("Float32Array, int key", intKeyTyped, f32, "base: int key");
row("array, double key from /", halfKey, ints, "base: (i & 63) * 2 / 2");
row("Float32Array, double key from /", halfKeyTyped, f32, "base: (i & 63) * 2 / 2");
row("array, key from a Float32Array", floatIndex, [ints, idx], "base: f32 index");
row("array, double counter key", doubleCounter, ints, "base: double counter");
row("array, key 1.5 (absent)", fractionKey, ints, "base: int key");
row("object, interned string key", stringKey, [obj, names], "base: key from an array");
row("object, string key made at run time", stringKey, [obj, madeNames], "base: key from an array");
row("array, index's text key", indexText, [ints, indexTexts], "base: key from an array");
row("array, \"length\" key", lengthKey, [ints, Array(8).fill("length")], "base: key from an array");
row("object, symbol key", symbolKey, [symObj, syms], "base: key from an array");
row("array store, int key", storeInt, ints.slice(), "base: int key");
row("array store, double key from /", storeHalf, ints.slice(), "base: (i & 63) * 2 / 2");
row("Float32Array store, double key from /", storeHalfTyped, f32.slice(), "base: (i & 63) * 2 / 2");

const pad = (s, n) => (s + " ".repeat(n)).slice(0, n);
const num = (x) => (x < 100 ? x.toFixed(2) : x.toFixed(0)).padStart(7);
const byName = new Map(rows.map((r) => [r[0], r[1]]));
print_(pad("ns per read", 40) + "    all   - base");
let check = 0;
for (const [name, ns, base, sum] of rows) {
  const b = base !== undefined && byName.has(base) ? num(ns - byName.get(base)) : "";
  print_(pad(name, 40) + num(ns) + b);
  check += sum;
}
print_("checksum " + check);

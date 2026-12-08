// Micro benchmarks of Map and Set: `get` / `has` by key kind, and `for..of` over a map's values,
// keys and entries and over a set. Not one of bench/run.ts's programs (it prints a table of its
// own): `tsun-dev run bench/micro/collections.js`, or `node bench/micro/collections.js [filter]`
// for V8's numbers (`--jitless` for its interpreter).
//
// Each case is a function of its own (its call sites see one kind of value) run `ROUNDS` times;
// a row is the best round, in nanoseconds per operation: a `get` / `has`, a whole loop over the
// collection, and per element of it. `get` and `has` rows are also given minus the loop that
// does the same work around them without the call (`base`).

const now_ = typeof now === "function" ? now : () => performance.now();
const print_ = typeof print === "function" ? print : console.log;
// A part of a row's name runs only those rows: node's first argument, or a `FILTER` the file is
// given before this one (tsun-dev runs a file with no arguments).
const filter = typeof FILTER === "string" ? FILTER : typeof process !== "undefined" ? process.argv[2] : undefined;
const ROUNDS = 7;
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

// The loops around the calls, with the call replaced by what it is given.
function baseInt(m, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = i & 7;
    if (x !== undefined) s++;
  }
  return s;
}
function baseArray(ks, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = ks[i & 7];
    if (x !== undefined) s++;
  }
  return s;
}
function baseConcat(m, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = "key" + (i & 7);
    if (x !== undefined) s++;
  }
  return s;
}

function getIntHit(m, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = m.get(i & 7);
    if (x !== undefined) s++;
  }
  return s;
}
function getIntMiss(m, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = m.get((i & 7) + 1000);
    if (x !== undefined) s++;
  }
  return s;
}
function getIntBig(m, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = m.get(i & 1023);
    if (x !== undefined) s++;
  }
  return s;
}
function hasInt(m, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = m.has(i & 7);
    if (x !== undefined) s++;
  }
  return s;
}
function setHasInt(st, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = st.has(i & 7);
    if (x !== undefined) s++;
  }
  return s;
}
function getShortLiteral(m, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = m.get("k3");
    if (x !== undefined) s++;
  }
  return s;
}
function getLongLiteral(m, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = m.get("position.velocity.xy");
    if (x !== undefined) s++;
  }
  return s;
}
// Keys read from an array of strings equal to the map's but other cells.
function getShortCells([m, ks], n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = m.get(ks[i & 7]);
    if (x !== undefined) s++;
  }
  return s;
}
function getLongCells([m, ks], n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = m.get(ks[i & 7]);
    if (x !== undefined) s++;
  }
  return s;
}
function hasLongCells([m, ks], n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = m.has(ks[i & 7]);
    if (x !== undefined) s++;
  }
  return s;
}
function getConcat(m, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = m.get("key" + (i & 7));
    if (x !== undefined) s++;
  }
  return s;
}
function getStringMiss([m, ks], n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const x = m.get(ks[i & 7]);
    if (x !== undefined) s++;
  }
  return s;
}

// Loops over a collection, `n` elements in all.
function ofValues(m, n) {
  let s = 0;
  for (let r = n / m.size; r > 0; r--) for (const v of m.values()) s += v;
  return s;
}
function ofKeys(m, n) {
  let s = 0;
  for (let r = n / m.size; r > 0; r--) for (const k of m.keys()) s += k;
  return s;
}
function ofEntries(m, n) {
  let s = 0;
  for (let r = n / m.size; r > 0; r--) for (const [k, v] of m) s += v;
  return s;
}
function ofEntriesCall(m, n) {
  let s = 0;
  for (let r = n / m.size; r > 0; r--) for (const e of m.entries()) s += e[1];
  return s;
}
function ofSet(st, n) {
  let s = 0;
  for (let r = n / st.size; r > 0; r--) for (const v of st) s += v;
  return s;
}
function ofEntriesPair(m, n) {
  let s = 0;
  for (let r = n / m.size; r > 0; r--) for (const [k, v] of m.entries()) s += v;
  return s;
}
function ofSetEntries(st, n) {
  let s = 0;
  for (let r = n / st.size; r > 0; r--) for (const [a, b] of st.entries()) s += b;
  return s;
}
// `[k, v]` of arrays: `Object.entries` of an object made once, the same array of pairs, and an
// array's own `entries()`.
function ofObjectEntries(o, n) {
  let s = 0;
  const size = Object.keys(o).length;
  for (let r = n / size; r > 0; r--) for (const [k, v] of Object.entries(o)) s += v;
  return s;
}
function ofPairs(a, n) {
  let s = 0;
  for (let r = n / a.length; r > 0; r--) for (const [k, v] of a) s += v;
  return s;
}
function ofArrayEntries(a, n) {
  let s = 0;
  for (let r = n / a.length; r > 0; r--) for (const [i, v] of a.entries()) s += v;
  return s;
}
function ofArray(a, n) {
  let s = 0;
  for (let r = n / a.length; r > 0; r--) for (const v of a) s += v;
  return s;
}
function valuesCall(m, n) {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const it = m.values();
    if (it !== undefined) s++;
  }
  return s;
}

function intMap(size) {
  const m = new Map();
  for (let i = 0; i < size; i++) m.set(i, i);
  return m;
}
function intSet(size) {
  const st = new Set();
  for (let i = 0; i < size; i++) st.add(i);
  return st;
}
// Strings made at run time: each call gives other cells of the same contents.
function names(prefix) {
  const ks = [];
  for (let i = 0; i < 8; i++) ks.push(prefix + i);
  return ks;
}
function stringMap(ks) {
  const m = new Map();
  for (let i = 0; i < ks.length; i++) m.set(ks[i], i);
  return m;
}

const SHORT = "k";
const LONG = "position.velocity.x";
const literals = stringMap(names(SHORT));
literals.set("position.velocity.xy", 1);

const rows = [];
function row(name, f, arg, base, n = N) {
  if (filter && !name.includes(filter)) return;
  const [ns, sum] = best(f, arg, n);
  rows.push([name, ns, base, sum]);
}

const small = intMap(8);
row("base: int key", baseInt, small, undefined);
row("base: key from an array", baseArray, names(SHORT), undefined);
row("base: \"key\" + i", baseConcat, small, undefined);
row("map.get, int, hit (8 entries)", getIntHit, small, "base: int key");
row("map.get, int, miss (8 entries)", getIntMiss, small, "base: int key");
row("map.get, int, hit (1024 entries)", getIntBig, intMap(1024), "base: int key");
row("map.has, int (8 entries)", hasInt, small, "base: int key");
row("set.has, int (8 entries)", setHasInt, intSet(8), "base: int key");
row("map.get, short literal \"k3\"", getShortLiteral, literals, "base: int key");
row("map.get, 20-unit literal", getLongLiteral, literals, "base: int key");
row("map.get, short string, other cells", getShortCells, [stringMap(names(SHORT)), names(SHORT)], "base: key from an array");
row("map.get, 20-unit string, other cells", getLongCells, [stringMap(names(LONG)), names(LONG)], "base: key from an array");
row("map.has, 20-unit string, other cells", hasLongCells, [stringMap(names(LONG)), names(LONG)], "base: key from an array");
row("map.get, 20-unit string, miss", getStringMiss, [stringMap(names(LONG)), names("position.velocity.y")], "base: key from an array");
row("map.get, \"key\" + i made each call", getConcat, stringMap(names("key")), "base: \"key\" + i");
row("map.values() alone", valuesCall, small, "base: int key", N / 4);

const iters = [];
function iter(name, f, arg, size) {
  if (filter && !name.includes(filter)) return;
  const n = size >= 1000 ? 2000000 : 1000000;
  const [ns, sum] = best(f, arg, n);
  iters.push([name, ns * size, ns, sum]);
}
for (const size of [10, 1000]) {
  const m = intMap(size);
  iter(`for of map.values(), ${size}`, ofValues, m, size);
  iter(`for of map.keys(), ${size}`, ofKeys, m, size);
  iter(`for of map ([k, v]), ${size}`, ofEntries, m, size);
  iter(`for of map.entries() (e[1]), ${size}`, ofEntriesCall, m, size);
  iter(`for of map.entries() ([k, v]), ${size}`, ofEntriesPair, m, size);
  iter(`for of set.entries() ([a, b]), ${size}`, ofSetEntries, intSet(size), size);
  const o = {};
  for (let i = 0; i < size; i++) o["k" + i] = i;
  iter(`for of Object.entries(o) ([k, v]), ${size}`, ofObjectEntries, o, size);
  iter(`for of array of pairs ([k, v]), ${size}`, ofPairs, Object.entries(o), size);
  iter(`for of array.entries() ([i, v]), ${size}`, ofArrayEntries, Array.from({ length: size }, (_, i) => i), size);
  iter(`for of set, ${size}`, ofSet, intSet(size), size);
  iter(`for of array, ${size}`, ofArray, Array.from({ length: size }, (_, i) => i), size);
}

const pad = (s, n) => (s + " ".repeat(n)).slice(0, n);
const num = (x) => (x < 100 ? x.toFixed(1) : x.toFixed(0)).padStart(7);
const byName = new Map(rows.map((r) => [r[0], r[1]]));
print_(pad("ns per call", 40) + "    all   - base");
for (const [name, ns, base] of rows) {
  const b = base !== undefined && byName.has(base) ? num(ns - byName.get(base)) : "";
  print_(pad(name, 40) + num(ns) + b);
}
print_("");
print_(pad("ns", 40) + "   loop  element");
for (const [name, loop, el] of iters) print_(pad(name, 40) + num(loop) + num(el));
let check = 0;
for (const r of rows) check += r[3];
for (const r of iters) check += r[3];
print_("checksum " + check);

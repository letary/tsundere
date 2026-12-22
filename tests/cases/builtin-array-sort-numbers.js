// Sorts of numbers by `(a, b) => a - b` / `b - a` and without a comparator, which the engine may
// answer without a call or a string per comparison: every order must be the one the calls and the
// strings give, element by element (Object.is: -0 and 0 keep their order, NaN its places), so each
// sort is compared with the same comparator written so that it must be called. Orders that depend
// on the algorithm (a NaN difference compares as equal to everything) are not printed, only
// whether the two agree. Look-alike comparators must be called: each is compared with a copy of it
// that counts its calls.
const fmt = (a) => Array.from(a, (x) => (x === undefined ? "u" : Object.is(x, -0) ? "-0" : String(x))).join(" ");
const same = (a, b) => a.length === b.length && Object.keys(a).join() === Object.keys(b).join() && Array.from(a).every((x, i) => Object.is(x, b[i]));
let calls = 0;
const up = (a, b) => (calls++, a - b);
const down = (a, b) => (calls++, b - a);
function declUp(a, b) {
  return a - b;
}
const ups = [
  (a, b) => a - b,
  (a, b) => {
    return a - b;
  },
  function (a, b) {
    return a - b;
  },
  declUp,
  { cmp(a, b) { return a - b; } }.cmp,
  (b, a) => b - a,
  (a, b) => {
    const d = a - b;
    return d;
  },
];
const downs = [
  (a, b) => b - a,
  (a, b) => {
    return b - a;
  },
  function (a, b) {
    return b - a;
  },
  (y, x) => x - y,
];

let seed = 12345;
const rnd = () => ((seed = (Math.imul(seed, 1103515245) + 12345) | 0) >>> 8) / (1 << 24);
const make = (n, f) => Array.from({ length: n }, (_, i) => f(i));
const arrays = {
  "empty": [],
  "one": [1],
  "two": [2, 1],
  "two NaN first": [NaN, 1],
  "two NaN last": [1, NaN],
  "ints": make(1000, () => Math.floor(rnd() * 1000) - 500),
  "doubles": make(1000, () => rnd() * 1000 - 500),
  "ints and doubles": make(1000, (i) => (i % 3 ? Math.floor(rnd() * 100) : rnd() * 100)),
  "NaN here and there": make(1000, () => (rnd() < 0.1 ? NaN : Math.floor(rnd() * 50))),
  "NaN first and last": [NaN, 3, 1, 2, NaN, 0, NaN],
  "zeros": make(200, () => [0, -0, 1, -1, 0.5][Math.floor(rnd() * 5)]),
  "zeros and NaN": make(200, () => [0, -0, NaN, -1][Math.floor(rnd() * 4)]),
  "infinities": make(300, () => [Infinity, -Infinity, NaN, 0, -0, 1e308, -1e308, 5e-324][Math.floor(rnd() * 8)]),
  "int32 ends": [2147483647, -2147483648, 0, -1, 1, 2147483647, -2147483648, 4294967296, -4294967296],
  "sorted": make(1000, (i) => i),
  "reversed": make(1000, (i) => 1000 - i),
  "all equal": make(500, () => 7),
  "all zeros": make(500, (i) => (i % 3 ? 0 : -0)),
  "runs": make(1000, (i) => (i % 100 < 50 ? i % 100 : 100 - (i % 100))),
  "100k ints": make(100000, () => Math.floor(rnd() * 100000)),
  "100k doubles with NaN": make(100000, () => (rnd() < 0.01 ? NaN : rnd())),
  "undefined and holes": [3, undefined, , 1, undefined, , 2, -0, 0, , 1],
  "undefined, holes and NaN": [3, undefined, , 1, NaN, undefined, , 2, -0, 0, , 1],
};
const printable = new Set(["empty", "one", "two", "int32 ends", "zeros", "undefined and holes"]);
for (const [name, arr] of Object.entries(arrays)) {
  const want = arr.slice().sort(up);
  const wantDown = arr.slice().sort(down);
  const wantTo = arr.toSorted(up);
  const wantToDown = arr.toSorted(down);
  const ok = ups.every((f) => same(arr.slice().sort(f), want) && same(arr.toSorted(f), wantTo));
  const okDown = downs.every((f) => same(arr.slice().sort(f), wantDown) && same(arr.toSorted(f), wantToDown));
  const rest = printable.has(name) ? " | " + fmt(want.slice(0, 40)) + " | " + fmt(wantDown.slice(0, 40)) : "";
  print(name, ok, okDown, rest);
}

// Typed arrays: their elements are numbers (BigInts for the BigInt kinds, which subtract as BigInts).
const typed = {
  "Float64Array": new Float64Array([3, -0, 0, 1.5, -Infinity, Infinity, -0, 2, 0, -1]),
  "Float64Array with NaN": new Float64Array([3, NaN, -0, 0, 1.5, -Infinity, NaN, Infinity, -0, 2]),
  "Float32Array": new Float32Array(make(500, () => (rnd() < 0.1 ? NaN : rnd() * 10 - 5))),
  "Int32Array": new Int32Array(make(500, () => Math.floor(rnd() * 4294967296) | 0)),
  "Uint8Array": new Uint8Array(make(500, () => Math.floor(rnd() * 256))),
  "Uint32Array": new Uint32Array(make(500, () => Math.floor(rnd() * 4294967296))),
};
for (const [name, t] of Object.entries(typed)) {
  const want = t.slice().sort(up);
  const wantDown = t.toSorted(down);
  const ok = ups.every((f) => same(t.slice().sort(f), want) && same(t.toSorted(f), want));
  const okDown = downs.every((f) => same(t.slice().sort(f), wantDown) && same(t.toSorted(f), wantDown));
  print(name, ok, okDown, name === "Float64Array" ? fmt(want) + " | " + fmt(wantDown) : "");
}
const t = (f) => {
  try {
    return fmt(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
print(t(() => new BigInt64Array([3n, 1n, 2n]).sort((a, b) => a - b)), t(() => new BigInt64Array([3n, 1n, 2n]).sort((a, b) => Number(a - b))));

// A value that is no number: the comparator runs (a string converts, an object's valueOf is called,
// a BigInt is a TypeError), as the counting copy does.
print(fmt([3, "2", 1, "10"].sort((a, b) => a - b)), fmt([3, "2", 1, "10"].toSorted((a, b) => b - a)), fmt([3, "x", 1].sort((a, b) => a - b)));
let valueOfs = 0;
const obj = { valueOf: () => (valueOfs++, 2) };
const withObj = [3, obj, 1, 4];
withObj.sort((a, b) => a - b);
print(withObj.indexOf(obj), valueOfs > 0);
print(t(() => [3, 1n, 2].sort((a, b) => a - b)), t(() => [3, 1n, 2].sort(up)), t(() => [1, 2, 3n].toSorted((a, b) => b - a)));
print(t(() => [1, 2].sort(1)), t(() => [1, 2].sort("a")));

// Look-alikes: whatever they answer must be what a call answers.
const looks = [
  [(a, b) => a + b, (a, b) => (calls++, a + b)],
  [(a, b) => a - a, (a, b) => (calls++, a - a)],
  [(a, b) => b - b, (a, b) => (calls++, b - b)],
  [(a, b, c) => a - b, (a, b, c) => (calls++, a - b)],
  [(a, b, c) => a - c, (a, b, c) => (calls++, a - c)],
  [(a, ...r) => a - r[0], (a, ...r) => (calls++, a - r[0])],
  [(a = 0, b) => a - b, (a = 0, b) => (calls++, a - b)],
  [({ x }, b) => x - b, ({ x }, b) => (calls++, x - b)],
  [(a, b) => a - b - 0, (a, b) => (calls++, a - b - 0)],
  [(a, b) => -(a - b), (a, b) => (calls++, -(a - b))],
  [(a, b) => a * b, (a, b) => (calls++, a * b)],
  [(a, b) => a < b, (a, b) => (calls++, a < b)],
  [function (a, b) { return this ? a - b : b - a; }, function (a, b) { calls++; return this ? a - b : b - a; }],
  [function (a, b) { return arguments.length - 2 + a - b; }, function (a, b) { calls++; return arguments.length - 2 + a - b; }],
  [async (a, b) => a - b, async (a, b) => (calls++, a - b)],
  [function* (a, b) { return a - b; }, function* (a, b) { calls++; return a - b; }],
  [((a, b) => a - b).bind(null), up],
  [((a, b) => b - a).bind(null, 5), (a, b) => (calls++, a - 5)],
];
const sample = arrays["NaN here and there"].slice(0, 200).concat(arrays["zeros"].slice(0, 50));
print(looks.map(([f, g]) => same(sample.slice().sort(f), sample.slice().sort(g)) && same(sample.toSorted(f), sample.toSorted(g))).join(" "));
calls = 0;
sample.slice().sort((a, b) => (calls++, a - b));
print(calls > 0);

// The default order: the strings' code units, each number by its ToString text; equal texts (0 and
// -0) keep their order. Compared with indices sorted by the texts.
const byText = (a) => {
  const texts = a.map((x) => (x === undefined ? undefined : String(x)));
  const idx = a.map((_, i) => i).filter((i) => texts[i] !== undefined);
  idx.sort((i, j) => (texts[i] < texts[j] ? -1 : texts[i] > texts[j] ? 1 : 0));
  return idx.map((i) => a[i]).concat(a.filter((x) => x === undefined));
};
const plain = {
  "lengths and signs": [10, 9, 1, -1, -10, 100, 2, 0, 1000000000, -1000000000, 2147483647, -2147483648, 21, 3, 30, 300, -3, -30, 1, 10],
  "lengths, signs and -0": [10, 9, 1, -1, -10, 100, 2, 0, -0, 1000000000, -1000000000, 2147483647, -2147483648, 21, 3, 30, 300, -3, -30],
  "doubles": [1e21, 1e-7, 0.1, -0, NaN, Infinity, -Infinity, 1.5, -1.5, 5e-324, 1.7976931348623157e308, 123456789012345680000, 0.000001, 1e-6, 0, 10, 2, 1e20, -1e-7, 0.5],
  "long texts": [-0.0000012345678901234567, -1.2345678901234567e-308, -123456789012345680000, 1.2345678901234567e-7, 0.0000012345678901234567],
  "ints and doubles": [3, 2.5, 25, 2, 0.25, -2.5, -25, 1e-7, 100, 1],
  "mixed with strings": [10, "9", 1, "a", -0, "-0", 0, "", "1", NaN, "NaN", true, null],
  "with undefined": [3, undefined, 20, , 1, undefined, -0, 0],
  "random ints": make(10000, () => Math.floor(rnd() * 4294967296) - 2147483648),
  "random small ints": make(10000, () => Math.floor(rnd() * 2000) - 1000),
  "random doubles": make(10000, () => (rnd() - 0.5) * 10 ** Math.floor(rnd() * 60 - 30)),
};
for (const [name, a] of Object.entries(plain)) {
  const r = a.slice().sort();
  const r2 = a.toSorted();
  const s = byText(a);
  print(name, same(r.slice(0, s.length), s), same(r2.slice(0, s.length), s), a.length < 30 ? fmt(r) : "");
}

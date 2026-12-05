// The sort of the number typed arrays. Without a comparator the order is numeric: -0 before +0,
// NaN last, for every element type, short arrays and long ones (sorted at once by the elements'
// bits); a view sorts its own elements only. With a comparator: stable, its result through
// ToNumber, one that throws leaves the array as it was, one that writes the array is overwritten
// by the sorted values. toSorted makes an array of the same type and leaves the original.
const t = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
const show = (a) => Array.from(a, (x) => (Object.is(x, -0) ? "-0" : String(x))).join(" ");
const types = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array];
const mixed = [5, -1, 0, -0, 127, -128, 300, -300, 2 ** 31, -(2 ** 31), 2 ** 32 - 1, 1.5, -2.5, NaN, Infinity, -Infinity, 70000, -70000, 3, 0];
for (const T of types) {
  const a = new T(mixed);
  const before = show(a);
  print(T.name, show(a.toSorted()), show(a) === before, show(a.sort()), a.sort() === a);
}
// Doubles that differ only in their low bits, and in their sign.
const tiny = new Float64Array([1 + 2 ** -52, 1, -1 - 2 ** -52, -1, 5e-324, -5e-324, -0, 0, 2 ** -1074, Number.MAX_VALUE, -Number.MAX_VALUE, NaN, -NaN]);
print(show(tiny.sort()));
const tinyF = new Float32Array([1 + 2 ** -23, 1, -1, -1 - 2 ** -23, 1e-45, -1e-45, -0, 0, NaN, 3.4e38, -3.4e38]);
print(show(tinyF.sort()));
// A NaN of other bits is a NaN still, and sorts last.
const nanBits = new Float64Array(4);
const dv = new DataView(nanBits.buffer);
dv.setUint32(4, 0xfff80001, true);
dv.setUint32(12, 0x7ff00001, true);
nanBits[2] = -3;
nanBits[3] = 2;
print(show(nanBits.sort()), nanBits.filter((x) => x !== x).length);

// Long arrays: every element type against the order a comparator gives.
let seed = 12345;
const next = () => (seed = (Math.imul(seed, 1103515245) + 12345) >>> 0);
for (const T of types) {
  for (const n of [255, 256, 1000, 5000]) {
    const a = new T(n);
    for (let i = 0; i < n; i++) {
      const r = next();
      // Some arrays of a few values only (most of their bytes the same), some of any.
      a[i] = n === 1000 ? (r % 7) - 3 : T === Float32Array || T === Float64Array ? (r / 2 ** 32 - 0.5) * 2 ** ((r % 64) - 20) : r - 2 ** 31;
    }
    if (n === 5000 && (T === Float32Array || T === Float64Array)) {
      a[17] = NaN;
      a[100] = -0;
      a[200] = 0;
      a[300] = -0;
      a[4000] = NaN;
    }
    const want = Array.from(a).sort((x, y) => (x !== x ? (y !== y ? 0 : 1) : y !== y ? -1 : x < y ? -1 : x > y ? 1 : Object.is(x, -0) && Object.is(y, 0) ? -1 : Object.is(x, 0) && Object.is(y, -0) ? 1 : 0));
    const got = a.toSorted();
    const same = want.every((x, i) => Object.is(x, got[i]));
    a.sort();
    print(T.name, n, same, Array.from(a).every((x, i) => Object.is(x, got[i])), show(got.subarray(0, 3)), show(got.subarray(n - 3)));
  }
}
// A view sorts its own elements; the rest of the buffer stays.
const whole = new Int16Array([9, 8, 7, 6, 5, 4, 3, 2, 1, 0]);
whole.subarray(2, 7).sort();
print(show(whole));
const wide = new Float64Array(300).map((_, i) => 300 - i);
new Float64Array(wide.buffer, 8 * 10, 280).sort();
print(show(wide.subarray(0, 12)), show(wide.subarray(288)));
print(show(new Float64Array(0).sort()), show(new Int8Array([7]).sort()), show(new Uint8Array(3).toSorted()));

// With a comparator: stable, descending, the result's ToNumber.
const keys = new Int32Array([30, 11, 20, 31, 10, 21, 32, 12, 22]);
print(show(keys.toSorted((a, b) => Math.trunc(a / 10) - Math.trunc(b / 10))), show(keys.toSorted((a, b) => b - a)));
print(show(new Float64Array([3, 1, 2]).sort((a, b) => "" + (a - b))), show(new Float64Array([3, 1, 2]).sort(() => NaN)), show(new Float64Array([3, 1, 2]).sort((a, b) => ({ valueOf: () => a - b }))));
print(show(new Float32Array([0.5, -0, 0, NaN, -1]).sort((a, b) => (a !== a) - (b !== b) || a - b)));
// The comparator sees numbers of the element type.
const seen = new Set();
new Uint32Array([4294967295, 1, 2147483648]).sort((a, b) => (seen.add(typeof a + ":" + a).add(typeof b + ":" + b), a - b));
print([...seen].sort().join(" "));
// A comparator that throws: the array is as it was; the comparator's TypeError comes first.
const keep = new Int32Array([5, 4, 3, 2, 1, 0, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 9, 8]);
let calls = 0;
print(t(() => keep.sort((a, b) => {
  if (++calls === 5) throw new RangeError("stop");
  return a - b;
})), show(keep));
print(t(() => keep.sort(1)), t(() => keep.toSorted("x")), t(() => Int8Array.prototype.sort.call([2, 1])), t(() => Int8Array.prototype.toSorted.call({ length: 1 })));
// A comparator that writes the array: the values read first, sorted, written over what it wrote.
const mut = new Float64Array([4, 3, 2, 1, 0]);
print(show(mut.sort((a, b) => {
  mut[0] = 100;
  mut.fill(-1, 1);
  return a - b;
})));
// Long arrays with a comparator: stable on equal keys, the same order as Array's sort.
const pairs = new Float64Array(3000);
for (let i = 0; i < pairs.length; i++) pairs[i] = (next() % 50) + i / 10000;
const byKey = (a, b) => Math.floor(a) - Math.floor(b);
const viaArray = Array.from(pairs).sort(byKey);
print(pairs.toSorted(byKey).every((x, i) => x === viaArray[i]), show(pairs.sort(byKey).subarray(0, 3)));
const ints = new Uint16Array(2000).map(() => next() % 65536);
const desc = ints.toSorted((a, b) => b - a);
print(desc.every((x, i) => i === 0 || desc[i - 1] >= x), desc.length, desc.constructor.name, ints.toSorted().every((x, i, s) => i === 0 || s[i - 1] <= x));

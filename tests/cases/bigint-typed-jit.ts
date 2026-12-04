// @jit: make4, makeN, fromIt, setIt, toArr, readAll, writeAll, known, knownW, spreadIt, pairs
// BigInt64Array and BigUint64Array in compiled code: `new T(n)` made inline (a constant length) or
// by the VM's lean form, `T.from(x)`, `t.set(x)` and `Array.from(t)` as lean calls where the
// operands are what the lean form takes (an array of BigInts, a typed array of BigInts) and the
// call where they are not (numbers, a typed array of numbers: the TypeErrors); untyped element
// reads and writes of compiled code (a read makes a BigInt, a write converts with ToBigInt), and
// a typed array known at the entry whose element type has no inline path (its reads and writes
// through the handler). Each function warmed with numbers' arrays first, then given the BigInts'.
const t = (f: () => any): string => {
  try {
    return String(f());
  } catch (e: any) {
    return e.name + ": " + e.message;
  }
};
function make4(k: i32): any {
  let s = 0n;
  let h: i32 = 0;
  for (let i: i32 = 0; i < k; i++) {
    const v = new BigInt64Array(4);
    v[0] = BigInt(i) - 2n ** 63n;
    v[3] = 2n ** 64n + BigInt(i);
    s += v[0] + v[1] + v[3];
    h = i32(i32(h * 31 + i) + i32(i * 7 - 3)) & 0xffff;
    h = i32(h ^ (i << 3)) | i32(i >> 1);
  }
  return s + BigInt(h);
}
function makeN(n: number): any {
  let s = 0n;
  let h: i32 = 0;
  for (let i: i32 = 0; i < 3; i++) {
    const v = new BigUint64Array(n);
    if (v.length > 0) v[0] = -1n;
    s += v.length > 0 ? v[0] : 0n;
    h = i32(i32(h * 31 + i) + i32(i * 7 - 3)) & 0xffff;
    h = i32(h ^ (i << 3)) | i32(i >> 1);
  }
  return s + BigInt(h);
}
function fromIt(T: any, src: any): any {
  let r = "";
  for (let i: i32 = 0; i < 3; i++) r = T.from(src).join();
  return r;
}
function setIt(dst: any, src: any): any {
  for (let i: i32 = 0; i < 3; i++) dst.set(src);
  return dst.join();
}
function toArr(src: any): any {
  let r: any[] = [];
  for (let i: i32 = 0; i < 2; i++) r = Array.from(src);
  return r.map((x: any) => typeof x + ":" + x).join();
}
function spreadIt(src: any): any {
  let r: any[] = [];
  for (let i: i32 = 0; i < 2; i++) r = [...src];
  return r.join();
}
function readAll(a: any, n: i32): any {
  let s: any = a.length > 0 && typeof a[0] === "bigint" ? 0n : 0;
  for (let i: i32 = 0; i < n; i++) s = s + a[i];
  return s;
}
function writeAll(a: any, n: i32, v: any): any {
  for (let i: i32 = 0; i < n; i++) a[i] = v;
  return a.join();
}
function known(a: Float64Array, n: i32): any {
  let m: any = 0;
  for (let i: i32 = 0; i < n; i++) m = a[i];
  return m;
}
function knownW(a: Float64Array, n: i32, v: f64): any {
  for (let i: i32 = 0; i < n; i++) a[i] = v;
  return a.join();
}
function pairs(a: any): any {
  const p = [a[0], a[1], a[2], a[3], a[4], a[5]];
  return p.join();
}
// Warm with the numbers' arrays.
let w = 0;
for (let k: i32 = 0; k < 300; k++) {
  w += Number(make4(2)) + Number(makeN(2));
  w += fromIt(Float32Array, [1, 2]).length + setIt(new Float64Array(2), [1, 2]).length + toArr(new Int8Array(2)).length;
  w += spreadIt(new Uint8Array(2)).length + readAll(new Float64Array([1, 2]), 2) + writeAll(new Int16Array(2), 2, 7).length;
  w += known(new Float64Array([4, 5]), 2) + knownW(new Float64Array(2), 2, 1.5).length + pairs(new Float32Array(6)).length;
}
print(w);
const b = new BigInt64Array([1n, -2n, 2n ** 63n - 1n]);
const u = new BigUint64Array([1n, 2n ** 64n - 1n, 3n]);
print(make4(5), makeN(4), makeN(0), makeN(80), makeN(1.0), t(() => makeN("2")));
print(fromIt(BigInt64Array, [1n, -1n, 2n ** 64n + 3n]), fromIt(BigUint64Array, [-1n]), fromIt(BigInt64Array, u), fromIt(BigUint64Array, b));
print(t(() => fromIt(BigInt64Array, [1, 2])), t(() => fromIt(BigInt64Array, new Float64Array(2))), t(() => fromIt(Float64Array, b)), t(() => fromIt(Float64Array, [1n])));
print(fromIt(BigInt64Array, ["5", true]), fromIt(BigInt64Array, { length: 2, 0: 9n, 1: 8n }), fromIt(BigUint64Array, []));
print(setIt(new BigInt64Array(4), [7n, -7n]), setIt(new BigUint64Array(3), b), setIt(new BigInt64Array(3), u), t(() => setIt(new BigInt64Array(2), [1])));
print(t(() => setIt(new BigInt64Array(2), new Int8Array(1))), t(() => setIt(new Float32Array(2), b.subarray(0, 1))), t(() => setIt(new BigInt64Array(1), [1n, 2n])));
print(toArr(b), toArr(u), spreadIt(b), spreadIt(u.subarray(1)));
print(readAll(b, 3), readAll(u, 3), t(() => readAll(b, 5)), readAll([1n, 2n], 2));
print(writeAll(new BigInt64Array(2), 2, -5n), writeAll(new BigUint64Array(2), 2, -5n), t(() => writeAll(new BigInt64Array(2), 2, 5)), writeAll(new BigInt64Array(2), 2, "6"));
print(t(() => known(b as any, 3)), t(() => typeof known(u as any, 2)), t(() => known(b as any, 9)), t(() => knownW(b as any, 2, 1)), t(() => knownW(u as any, 0, 1)), b.join());
print(pairs(new BigInt64Array([1n, 2n, 3n, 4n, 5n, 6n])), pairs(new BigUint64Array(6).fill(-1n)), pairs(new BigInt64Array(3)));
// Dense arrays of numbers (`f64[]`, `i32[]`) into the BigInts' types: refused by the one-pass
// fills, and ToBigInt's TypeError on the first element.
const dense: f64[] = [1.5, 2];
const ints: i32[] = [3, 4];
print(t(() => BigInt64Array.from(dense)), t(() => new BigUint64Array(ints)), t(() => new BigInt64Array(2).set(dense)), t(() => fromIt(BigInt64Array, ints)));
print(t(() => setIt(new BigInt64Array(2), dense)), t(() => setIt(new BigUint64Array(2), ints)), fromIt(Float32Array, dense), setIt(new Int8Array(2), ints));
// The numbers' arrays after: their paths are as they were.
print(make4(1), fromIt(Float32Array, [1.5]), setIt(new Uint8Array(2), [300, -1]), toArr(new Float64Array([0.5])), known(new Float64Array([9]), 1), knownW(new Float64Array(1), 1, 2));

// @engine: a struct's fields and a dense array's elements convert what is stored into them (docs/language.md, "Struct classes", "Dense arrays"), where node stores the value: the expected output is the interpreter's, which compiled code must give on every executor.
// @jit: dot, fill, gray, total, lens, copyInto
// Elements in compiled code: dense arrays (`f64[]`, `i32[]`) read and written by the guarded
// instructions, the gates of an element (`GetNumF`) on every kind of array, untyped reads and
// writes of ordinary, dense and typed arrays; each with its misses: an ordinary array where a
// dense one is predicted, a typed array, holes, an index past the end, a negative one, one that is
// a double, a string, an object whose `valueOf` runs (and throws), an array-like.
function dot(a: f64[], b: f64[], n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) s += a[i] * b[i];
  return s;
}
const da: f64[] = [1, 2, 3, 4];
const db: f64[] = [0.5, 0.25, 2, -1];
print(dot(da, db, 4), dot(da, db, 6), dot([1, 2, 3] as f64[], db, 3));
print(dot(new Float64Array([1, 2, 3]) as any, new Int16Array([4, 5, -6]) as any, 3));
const holey: any[] = [1, , 3];
print(dot(holey as f64[], [1, 1, 1] as f64[], 3));
let calls = 0;
const tricky = { valueOf() { calls++; if (calls === 2) throw new RangeError("second"); return 2; } };
try {
  print(dot([tricky, tricky, 3] as any, [1, 1, 1] as f64[], 3));
} catch (e) {
  print("caught", (e as Error).name, calls);
}
function fill(a: f64[], n: i32, v: f64): number {
  for (let i: i32 = 0; i < n; i++) a[i] = v * i;
  let s = 0;
  for (let i: i32 = 0; i < a.length; i++) s += a[i];
  return s;
}
const fa: f64[] = [0, 0, 0, 0];
print(fill(fa, 4, 1.5), fa.join(","));
const plain: any[] = [9, 9, 9];
print(fill(plain as f64[], 3, 2), plain.join(","));
try {
  print(fill([0, 0] as f64[], 4, 1));
} catch (e) {
  print("caught", (e as Error).name);
}
function gray(px: Uint8ClampedArray, out: any): number {
  let n = 0;
  for (let p = 0; p < px.length; p += 4) {
    const g = (px[p] * 77 + px[p + 1] * 150 + px[p + 2] * 29) >> 8;
    out[p >> 2] = g;
    n++;
  }
  return n;
}
const px = new Uint8ClampedArray([255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 10, 20, 30, 255]);
const outs: any[] = [new Uint8Array(4), new Float32Array(4), new Int16Array(4), [0, 0, 0, 0], new Uint8ClampedArray(2), {}];
for (const o of outs) print(gray(px, o), Array.from(o as ArrayLike<number>).join(","), (o as any)[3]);
function total(xs: any, k: i32): number {
  let s = 0;
  for (let i: i32 = -1; i < k; i++) s += f64(xs[i]);
  return s;
}
print(total([1, 2, 3], 4), total(new Uint32Array([4294967295, 1]), 2), total("123", 3), total({ 0: 5, 1: "6", length: 2 }, 2));
print(total([1.5, 2.5], 2), total([{ valueOf: () => 7 }, null, undefined, true], 4));
function lens(xs: f64[], ys: Float32Array, n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) s += xs.length + ys.length;
  return s;
}
print(lens([1, 2] as f64[], new Float32Array(3), 2), lens({ length: 5 } as any, { length: "6" } as any, 2));
function copyInto(dst: any, src: any, n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) {
    dst[i] = src[i];
    s += i;
  }
  return s + dst.length;
}
const dense: f64[] = [0, 0, 0];
print(copyInto(dense, [1, 2.5, "3"], 3), dense.join(","), copyInto(new Float32Array(2), [1.1, -2], 2), copyInto(new Uint8ClampedArray(3), [300, -5, 1.5], 3));
const ints: i32[] = [0, 0];
print(copyInto(ints, [7, 8.9], 2), ints.join(","), copyInto([] as any[], ["a", "b"], 2));

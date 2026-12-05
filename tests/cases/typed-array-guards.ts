// Guarded typed-array elements (docs/language.md, "Dense arrays"): a place declared with a typed
// array's class predicts it, so `t[i]` in typed code reads the element as its type has it (a double,
// or an int32 for the integer types that fit one) and a write converts as the element type does:
// Uint8ClampedArray clamps and rounds to even, the integer types wrap, Float32Array rounds to a
// float. An index past the end, negative or not an integer, and any other receiver, run the code
// as written: reads give undefined (NaN in arithmetic), writes are ignored.
function gray(a: Uint8ClampedArray, n: i32): void {
  for (let p: i32 = 0; p < n; p = i32(p + 4)) {
    const g: i32 = i32(a[p] * 77 + a[p + 1] * 150 + a[p + 2] * 29) >> 8;
    a[p] = g;
    a[p + 1] = g;
    a[p + 2] = g;
  }
}
function blurRow(s: Uint8ClampedArray, d: Uint8ClampedArray, n: i32): void {
  const m: i32 = i32(n - 1);
  for (let i: i32 = 1; i < m; i++) d[i] = (s[i - 1] + s[i] + s[i + 1]) / 3;
}
function put8(a: Int8Array, i: number, v: f64): void {
  a[i] = v;
}
function putC(a: Uint8ClampedArray, i: number, v: f64): void {
  a[i] = v;
}
function putF(a: Float32Array, i: number, v: f64): void {
  a[i] = v + 0.1;
}
function putU(a: Uint32Array, i: number, v: i32): void {
  a[i] = v;
}
function getF(a: Float64Array, i: number): number {
  return a[i] * 2;
}
function getU(a: Uint32Array, i: number): number {
  return a[i] + 1;
}
function getI(a: Int16Array, i: number): number {
  return a[i] * 3;
}
const img = new Uint8ClampedArray([10, 200, 30, 255, 250, 250, 250, 255, 0, 0, 0, 0]);
gray(img, 12);
print(Array.from(img).join(","));
const out = new Uint8ClampedArray(6);
blurRow(new Uint8ClampedArray([0, 255, 255, 1, 2, 3]), out, 6);
print(Array.from(out).join(","));
const i8 = new Int8Array(4);
const c8 = new Uint8ClampedArray(6);
const f32 = new Float32Array(3);
const u32 = new Uint32Array(3);
for (const [i, v] of [[0, 127], [1, 128], [2, -129.7], [3, 300.5], [4, 1], [-1, 5], [1.5, 6]] as [number, number][]) {
  put8(i8, i, f64(v));
  putC(c8, i, f64(v));
  putC(c8, 5, 2.5);
}
putC(c8, 4, -3);
putC(c8, 0, 0 / 0);
putF(f32, 0, 1);
putF(f32, 2, 1e40);
putF(f32, 5, 1);
putU(u32, 0, -1);
putU(u32, 1, 7);
print(Array.from(i8).join(","), Array.from(c8).join(","), Array.from(f32).join(","), Array.from(u32).join(","));
const f64a = new Float64Array([1.5, -2, NaN]);
const i16 = new Int16Array([-3, 32767]);
print(getF(f64a, 0), getF(f64a, 2), getF(f64a, 3), getF(f64a, -1), getF([4] as any, 0), getF(i16 as any, 1));
print(getU(u32, 0), getU(u32, 1), getU(u32, 9), getI(i16, 0), getI(i16, 1), getI(i16, 2), getI(f64a as any, 0), getI([1, 2] as any, 1));
// Another typed array where one type is predicted: read as its own type.
gray(new Uint8Array([1, 2, 3, 4]) as any, 4);
blurRow(new Float32Array([1, 2, 4, 8]) as any, out, 4);
print(Array.from(out).join(","));

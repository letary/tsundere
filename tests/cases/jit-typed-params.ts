// @jit: copyScaled, sumAll, plainLoop, written, withCall
// A parameter no instruction of a compiled function writes holds the same value throughout, so
// compiled code tests once, at its entry, whether it is a typed array (and finds its element type,
// data and length): each access then tests the index alone. Every element type, through the guarded
// reads and writes, the element gates, the typed writes with no miss and the generic element
// instructions; receivers that are no typed array (an ordinary array, a dense one, an object, null),
// zero-length arrays, indices past the end, negative and not integers; a parameter the function
// writes, and one that a call in the loop leaves alone.
const types = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array];

function copyScaled(src: Float64Array, dst: Uint8ClampedArray, k: f64, n: i32): void {
  for (let i: i32 = 0; i < n; i++) {
    const v: f64 = src[i] * k;
    dst[i] = v;
  }
}
function sumAll(a: Int32Array, b: Float32Array, n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) {
    s += a[i] + b[i];
    b[i] = s;
  }
  return s;
}
// Untyped accesses compiled with the typed ones around them.
function plainLoop(a: any, n: i32): string {
  let out = "";
  for (let i: i32 = -1; i < n; i++) {
    const x = a[i];
    a[i] = i * 2.5;
    out += x + ",";
  }
  return out + " " + Array.from(a as ArrayLike<number>).join(",");
}
// A parameter the function writes is tested at each access.
function written(a: Uint8Array, b: Uint8Array, n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) {
    s += a[i];
    if (i === 1) a = b;
  }
  return s;
}
let calls = 0;
function bump(): void {
  calls++;
}
function withCall(a: Int16Array, n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) {
    bump();
    s += a[i] * 2;
    a[i] = i;
  }
  return s;
}

const src = new Float64Array([0.5, 1.5, 2.5, -3, 300, NaN, 254.5, 255.5]);
for (const T of types) {
  const d = new T(8) as any;
  copyScaled(src, d, 1, 8);
  print(T.name, Array.from(d as ArrayLike<number>).join(","));
}
// Not what was declared: an ordinary array, a dense one, an object, null (the code as written).
const plain: number[] = [0, 0, 0];
copyScaled(src, plain as any, 2, 3);
const dense: f64[] = [9, 9, 9];
copyScaled(src, dense as any, 2, 3);
const obj: any = { length: 3 };
copyScaled(src, obj, 2, 3);
print(plain.join(","), dense.join(","), JSON.stringify(obj));
copyScaled(new Float64Array(0), new Uint8ClampedArray(0), 1, 0);
try {
  copyScaled(src, null as any, 1, 1);
} catch (e) {
  print("null:", (e as Error).name);
}
// Past the end: the reads give undefined (NaN), the writes do nothing.
const short = new Uint8ClampedArray(3);
copyScaled(src, short, 1, 8);
print(Array.from(short).join(","));
print(sumAll(new Int32Array([1, 2, 3, 4]), new Float32Array([0.5, 0.25, 0.125, 1]), 4), sumAll(new Int32Array(2), new Float32Array(4), 4));
print(sumAll([1, 2] as any, new Float32Array(2), 2), sumAll(new Int32Array([5]), [1, 2] as any, 2));
for (const T of types) print(T.name, plainLoop(new T(3), 4));
print(plainLoop([1, 2, 3], 4), plainLoop({ length: 2 }, 3));
print(written(new Uint8Array([1, 2, 3, 4]), new Uint8Array([10, 20, 30, 40]), 4), written(new Uint8Array([1, 2]), [5, 6, 7] as any, 3));
const h = new Int16Array([3, -4, 5]);
print(withCall(h, 3), withCall(h, 3), Array.from(h).join(","), calls, withCall(new Float64Array([1.5]) as any, 2));

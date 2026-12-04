// @jit: conv, storeBytes, storeInts, readInts
// ToInt32 of a double, which compiled code computes inline below 2^63 in magnitude and through the
// VM's function past it: the gate `i32(x)`, a double element read as an int32 (`GetNumW`), a double
// stored into an Int8, Uint8, Int32 or Uint32 array from typed code (`SetTypedF`) and from untyped
// code (`SetElem`, compiled by the `jit-all` executors). Every value around the edges: the halves,
// -0, the int32 and uint32 bounds, 2^53, 2^63 and its neighbours, 2^64, the largest doubles, the
// infinities, NaN.
let big = 1;
for (let i = 0; i < 63; i++) big = big * 2;
const edges: number[] = [
  0, -0, 0.5, -0.5, 1.5, -1.5, 2.7, -2.7, 127.5, 128, 255.5, 256, -129, 2147483647, 2147483647.9, 2147483648, -2147483648,
  -2147483649, 4294967295, 4294967295.5, 4294967296, 4294967297.5, -4294967297, 9007199254740992, 9007199254740994,
  -9007199254740994, big - 1024, big, -big, -big - 2048, big + 2048, big * 2, big * 2 + 4096 * 1024, 1e300, -1e300,
  Number.MAX_VALUE, Number.MIN_VALUE, Infinity, -Infinity, NaN,
];

function conv(xs: f64[], n: i32): string {
  const out: number[] = [];
  for (let i: i32 = 0; i < n; i++) {
    const x: f64 = xs[i];
    const w: i32 = i32(x);
    out.push(w, i32(x * 2) | 0, (x >> 1) + (x ^ 1));
  }
  return out.join(",");
}
print(conv(edges, i32(edges.length)));

function storeBytes(xs: f64[], a: Int8Array, b: Uint8Array, n: i32): void {
  for (let i: i32 = 0; i < n; i++) {
    const x: f64 = xs[i] * 1;
    a[i] = x;
    b[i] = x;
  }
}
function storeInts(xs: f64[], a: Int32Array, b: Uint32Array, n: i32): void {
  for (let i: i32 = 0; i < n; i++) {
    const x: f64 = xs[i] + 0;
    a[i] = x;
    b[i] = x;
  }
}
const n = edges.length;
const i8 = new Int8Array(n), u8 = new Uint8Array(n), i32a = new Int32Array(n), u32a = new Uint32Array(n);
storeBytes(edges, i8, u8, i32(n));
storeInts(edges, i32a, u32a, i32(n));
print(Array.from(i8).join(","));
print(Array.from(u8).join(","));
print(Array.from(i32a).join(","));
print(Array.from(u32a).join(","));

// The same stores from untyped code.
function plainStore(xs: number[], a: any): string {
  for (let i = 0; i < xs.length; i++) a[i] = xs[i];
  return Array.from(a as ArrayLike<number>).join(",");
}
print(plainStore(edges, new Int8Array(n)));
print(plainStore(edges, new Uint8Array(n)));
print(plainStore(edges, new Int32Array(n)));
print(plainStore(edges, new Uint32Array(n)));

// A double element read as an int32: an f64[] and a Float64Array.
function readInts(xs: f64[], ys: Float64Array, n: i32): string {
  let s: i32 = 0;
  const out: number[] = [];
  for (let i: i32 = 0; i < n; i++) {
    const a: i32 = i32(xs[i]);
    const b: i32 = i32(ys[i]);
    s = i32(s + a + b);
    out.push(a === b ? a : 0.5);
  }
  return out.join(",") + " " + s;
}
print(readInts(edges, new Float64Array(edges), i32(n)));

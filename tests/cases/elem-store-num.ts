// @jit: fillAll, putI, putF
// A typed value written to an element of a predicted dense or typed array, with nothing guarded in
// it (a typed local, a literal, arithmetic on them), is one instruction whose slow path is the
// generic write (`SetNumF` / `SetNumW`): every element type, the dense kinds (an f64 into an i32[]
// converted, the assignment's value kept), indices in range, at the length, past it, negative, not
// an integer; receivers that are not what was predicted (ordinary arrays, holey and frozen ones,
// objects with setters, proxies, zero-length typed arrays); typed code the JIT compiles.
function putI(a: Float64Array, i: number, v: i32) {
  const r = (a[i] = v);
  return r;
}
function putF(a: Float64Array, i: number, v: f64): f64 {
  const w: f64 = v * 1;
  a[i] = w;
  return w;
}
function putLitI(a: Int32Array, i: number): void {
  a[i] = 255;
}
function putLitF(a: Int32Array, i: number): void {
  a[i] = 2.5;
}
function putDenseF(a: f64[], i: number, v: i32): void {
  a[i] = v + 0;
}
const values: number[] = [0, -0, 1.5, -1.5, 127, 128, 255.5, 256, -129, 2147483647, -2147483648, 4294967295, 1e10, NaN, Infinity, -Infinity];
const types = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array];

// Every element type, every value, through the f64 and the i32 forms.
for (const T of types) {
  const a = new T(values.length);
  const b = new T(values.length);
  for (let i = 0; i < values.length; i++) {
    putF(a as any, i, f64(values[i]));
    putI(b as any, i, i32(values[i]));
  }
  print(T.name, Array.from(a as ArrayLike<number>).join(","), "|", Array.from(b as ArrayLike<number>).join(","));
}

// Indices: past the end, negative, not an integer, a double that is one, at the length.
const t = new Float64Array(3);
print(putF(t, 0, 1), putF(t, 2.0, 3), putF(t, 3, 9), putF(t, -1, 9), putF(t, 0.5, 9), putF(t, "1" as any, 2), Array.from(t).join(","));
print((t as any)[-1], (t as any)[0.5], (t as any)[3]);
const z = new Float64Array(0);
print(putF(z, 0, 1), z.length, (z as any)[0]);
const li = new Int32Array(2);
putLitI(li, 0);
putLitF(li, 1);
putLitI(li, 5);
print(Array.from(li).join(","));

// Dense arrays: a number of the kind, and an int32 into an f64[] (the dense kinds' own conversions
// and errors are elem-store-num-dense.ts's).
const df: f64[] = [1, 2, 3];
putDenseF(df, 0, 7);
putDenseF(df, 3, 8);
print(df.join(","), df.length);

// Receivers that are not what was predicted: the generic write, exactly.
const plain = [1, 2, 3];
putF(plain as any, 1, 2.5);
putI(plain as any, 3, 4);
putI(plain as any, 5, 6);
print(plain.join(","), plain.length, 4 in plain);
const holey = [1, , 3];
putF(holey as any, 1, 9);
print(holey.join(","));
const frozen = Object.freeze([1, 2]);
try {
  putI(frozen as any, 0, 5);
} catch (e) {
  print("frozen:", (e as Error).name, frozen.join(","));
}
const seen: string[] = [];
const obj = { set 0(v: number) { seen.push("set " + v); } };
putF(obj as any, 0, 4.5);
putI(obj as any, 1, 3);
print(seen.join(";"), (obj as any)[1]);
const px = new Proxy([0, 0], { set(o: any, k, v) { seen.push(String(k) + "=" + v); o[k] = v * 10; return true; } });
putI(px as any, 1, 2);
print(seen.join(";"), px[1]);
const strict = new Proxy({}, { set() { return false; } });
try {
  putF(strict as any, 0, 1);
} catch (e) {
  print("proxy:", (e as Error).name);
}
try {
  putI(null as any, 0, 1);
} catch (e) {
  print("null:", (e as Error).name);
}

// In a loop the JIT compiles: every element type through both forms.
function fillAll(a: Uint8ClampedArray, b: Float32Array, c: i32[], n: i32): string {
  for (let i: i32 = 0; i < n; i++) {
    const v: f64 = i * 40.75 - 100;
    const w: i32 = i32(i * 70 - 300);
    a[i] = v;
    a[i + 1] = w;
    b[i] = v;
    c[i] = w;
  }
  return Array.from(a).join(",") + " " + Array.from(b).join(",") + " " + c.join(",");
}
const dense: i32[] = [0, 0, 0, 0, 0, 0, 0, 0];
print(fillAll(new Uint8ClampedArray(9), new Float32Array(8), dense, 8));
print(fillAll(new Uint8Array(9) as any, new Float64Array(8) as any, [9, 9, 9, 9, 9, 9, 9, 9] as any, 8));

// @jit: getWI, readW, pick, sumF, put, putW, copy, copyW, scale, bump, bumpF, len, gate, gates, elems, warm
// Typed code given a BigInt64Array or a BigUint64Array where a typed array of numbers was
// predicted (a parameter declared `Float64Array`, `Int32Array`, ...): an element of these is no
// number, so every guarded read and typed store misses (`GetTypedF` / `W`, `SetTypedF` / `W`),
// `SetNumF` / `W` take the generic write, and the code as written computes what the untyped text
// does: a BigInt read and returned or copied flows on, arithmetic with a number is the mixing
// TypeError, a number stored is ToBigInt's TypeError, a gate (`f64(a[i])`, `+a[i]`) ToNumber's.
// Each function is warmed with the arrays it predicts first, interpreted and compiled alike.
const t = (f: () => any): string => {
  try {
    return String(f());
  } catch (e: any) {
    return e.name + ": " + e.message;
  }
};
function getF(a: Float64Array, i: number): number {
  return a[i] * 2;
}
function getW(a: Int32Array, i: number): number {
  return a[i] + 1;
}
function getU(a: Uint32Array, i: number): number {
  return a[i] - 1;
}
function getWI(a: Int32Array, i: i32): i32 {
  return i32(a[i] + 1);
}
function readW(s: Int32Array, i: i32): i32 {
  const v: i32 = i32(s[i]);
  return i32(v + s[i + 1]);
}
function first(a: Float64Array): any {
  const v = a[0];
  return v;
}
function pick(a: Int32Array, i: i32): any {
  return i < a.length ? a[i] : -1;
}
function sumF(a: Float64Array, n: i32): number {
  let s = 0;
  for (let i: i32 = 0; i < n; i++) s += a[i];
  return s;
}
function put(a: Float64Array, i: number, v: f64): void {
  a[i] = v;
}
function putW(a: Uint8Array, i: number, v: i32): void {
  a[i] = v;
}
function copy(d: Float64Array, s: Float64Array, n: i32): void {
  for (let i: i32 = 0; i < n; i++) d[i] = s[i];
}
function copyW(d: Int32Array, s: Int32Array, n: i32): void {
  for (let i: i32 = 0; i < n; i++) d[i] = i32(s[i] + 1);
}
function scale(d: Float64Array, n: i32, k: f64): void {
  for (let i: i32 = 0; i < n; i++) d[i] = d[i] * k;
}
function bump(a: Int32Array, i: i32): void {
  a[i] += 1;
}
function bumpF(a: Float64Array, i: i32, k: f64): void {
  a[i] *= k;
}
function len(a: Float64Array): i32 {
  let c: i32 = 0;
  for (let i: i32 = 0; i < a.length; i++) c = i32(c + 1);
  return i32(c + a.length);
}
function gate(a: any, i: i32): f64 {
  return f64(a[i]) + 0.5;
}
function gates(a: any): f64 {
  const x0: f64 = f64(a[0]);
  const x1: f64 = f64(a[1]);
  const x2: f64 = f64(a[2]);
  return x0 + x1 * 10 + x2 * 100;
}
function elems(a: any): any {
  const r = [a[0], a[1], a[2], a[3]];
  return r;
}
function warm(k: i32): f64 {
  const f = new Float64Array([1.5, 2, 3, 4]);
  const w = new Int32Array([4, 5, 6, 7]);
  const u = new Uint32Array([7, 8, 9, 10]);
  const b = new Uint8Array(4);
  let s: f64 = 0;
  for (let j: i32 = 0; j < k; j++) {
    s += f64(getF(f, 1)) + f64(getW(w, 2)) + f64(getU(u, 0)) + f64(sumF(f, 4)) + len(f) + gate(f, 1) + gates(f);
    s += f64(first(f)) + f64(pick(w, 1));
    put(f, 3, 4);
    putW(b, 0, j);
    copy(f, f, 4);
    scale(f, 4, 1);
    bump(w, 3);
    copyW(w, w, 2);
    s += readW(w, 1);
    bumpF(f, 0, 1);
    s += f64((elems(f) as any)[0]) + getWI(w, 0);
  }
  return s;
}
print(warm(3000));

const s = new BigInt64Array([5n, -2n, 2n ** 63n - 1n, 7n]);
const u = new BigUint64Array([5n, 2n ** 64n - 2n, 1n, 9n]);
for (const a of [s, u] as any[]) {
  print(a.constructor.name, t(() => getF(a, 0)), t(() => getW(a, 1)), t(() => getU(a, 2)), t(() => getF(a, 9)), t(() => getW(a, -1)));
  print(t(() => first(a)), t(() => typeof first(a)), t(() => pick(a, 1)), t(() => pick(a, 3) + 1n), t(() => pick(a, 9)));
  // `s += a[i]` with an inferred `f64` sum is the gate `+a[i]` (the accepted deviation of
  // "Inference"): ToNumber's TypeError where the text throws the mixing one. The kind is the same.
  print(t(() => sumF(a, 4)).split(":")[0], t(() => sumF(a, 0)), t(() => len(a)));
  print(t(() => put(a, 0, 1.5)), t(() => putW(a, 1, 3)), t(() => put(a, 9, 1)), t(() => put(a, -1, 2)), a.join());
  const d = new (a.constructor as any)(4);
  copy(d, a, 4);
  print(d.join(), t(() => copy(d, a, 6)), d.join());
  print(t(() => readW(a, 0)), t(() => readW(a, 3)), t(() => copyW(d, a, 2)), t(() => copyW(d, new Int32Array([4, 5]) as any, 2)), t(() => copyW(new Int32Array(2), a, 0)), d.join());
  print(t(() => scale(d, 4, 2)), d.join(), t(() => bump(d, 0)), t(() => bumpF(d, 1, 2)), t(() => bump(d, 9)), t(() => getWI(a, 0)), t(() => getWI(a, 7)), d.join());
  print(t(() => gate(a, 0)), t(() => gate(a, 9)), t(() => gates(a)), t(() => gates([1, 2, 3])), t(() => gates(new Float32Array([1, 2, 3]))));
  print(t(() => (elems(a) as any[]).map((x: any) => typeof x + " " + x).join()), t(() => (elems([a[0], 2, "3"]) as any[]).join()));
}
// The predicted arrays still take the typed paths, before and after.
print(warm(10));
// A number array given where the code reads BigInts: the reverse.
function bigSum(a: any): any {
  let m = 0n;
  for (let i = 0; i < a.length; i++) m += a[i];
  return m;
}
print(bigSum(s), bigSum(u), t(() => bigSum(new Float64Array([1, 2]))), bigSum([1n, 2n]));

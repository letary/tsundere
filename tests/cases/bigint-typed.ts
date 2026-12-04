// @jit: gate, gateI, sumF, sumW, scale, mixed, kind
// A BigInt reaching typed code: a gate (`f64(x)` is `+x`, `i32(x)` is `x | 0`) throws the TypeError
// the untyped text throws, at the same point, interpreted and compiled; so does a gate of an element
// (`f64(a[i])`, `+a[i]`) and a typed parameter of a function called by name. Typed arithmetic next
// to BigInt code in the same function is unaffected, and a BigInt in an untyped place flows on.
function gate(x: any): f64 {
  return f64(x) * 2;
}
function gateI(x: any): i32 {
  return i32(i32(x) + 1);
}
function sumF(a: any, n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s += f64(a[i]);
  return s;
}
function sumW(a: any, n: i32): i32 {
  let s: i32 = 0;
  for (let i: i32 = 0; i < n; i++) s = i32(s + i32(a[i]));
  return s;
}
function scale(k: f64, b: any): any {
  const x: f64 = k * 3;
  return [x, b * 3n, b ** 2n, typeof b];
}
function mixed(n: i32, b: any): any {
  let s: f64 = 0;
  let m = b;
  for (let i: i32 = 0; i < n; i++) {
    s += i * 0.5;
    m = m * 2n + BigInt(i);
  }
  return [s, m];
}
const op = (f: () => any) => {
  try {
    return String(f());
  } catch (e: any) {
    return e.name + ": " + e.message;
  }
};
let acc = 0;
const nums = [1, 2.5, 3, 4];
for (let k = 0; k < 2000; k++) acc += gate(k) + gateI(k) + sumF(nums, 4) + sumW(nums, 4);
print(acc);
for (const v of [5, "6", true, null, undefined, 7n, -(2n ** 70n), Object(8n), { valueOf: () => 9n }, { valueOf: () => 10 }]) {
  print(op(() => gate(v)), op(() => gateI(v)), op(() => sumF([1, v, 2], 3)), op(() => sumW([1, v, 2], 3)), op(() => sumF(new Float64Array([1, 2]), 2)));
}
for (let k = 0; k < 1000; k++) scale(k, 2n);
print(op(() => scale(1.5, 4n).join()), op(() => scale(2, -(2n ** 64n)).join()), op(() => scale(1, 5).join()));
for (let k = 0; k < 100; k++) mixed(10, 1n);
print(op(() => mixed(100, 1n).join()), op(() => mixed(3, 7).join()));
// `typeof x === "bigint"` is a test of the tag, interpreted and compiled.
function kind(x: any, w: i32): i32 {
  const base: i32 = i32(w * 10);
  if (typeof x === "bigint") return i32(base + 1);
  return i32(base + ("number" == typeof x ? 2 : typeof x !== "bigint" ? 3 : 4));
}
let kinds = 0;
for (let k = 0; k < 3000; k++) kinds += kind(k % 3 === 0 ? BigInt(k) : k % 3 === 1 ? k : "s", 0);
let kindText = "";
for (const v of [0n, -1n, 2n ** 80n, 0, "0", null, undefined, {}, Object(1n), Symbol.iterator]) kindText += kind(v, 0);
print(kinds, kindText);
// Typed locals next to BigInt locals; a BigInt never takes an inferred number type.
function infer(b: any): any {
  let big = 1n;
  let n = 0;
  for (let i = 0; i < 70; i++) {
    big = big * 2n;
    n = n + 1;
  }
  const c = big | b;
  const d = ~c;
  return [n, big, c, d, -d, typeof c];
}
for (let k = 0; k < 200; k++) infer(3n);
print(op(() => infer(3n).join()), op(() => infer(-1n).join()), op(() => infer(1).join()));

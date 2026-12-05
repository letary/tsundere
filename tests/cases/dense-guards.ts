// Guarded element reads and writes (docs/language.md, "Dense arrays"): a place declared `f64[]` /
// `i32[]` is a prediction, so `a[i]` and `a.length` in typed code read the element unchecked when
// the array is a dense one of the kind and run the code as written otherwise: an ordinary array, a
// tuple, a typed array, an array-like object, a dense array of the other kind, a hole, an index
// past the end or not an integer, a string where a number should be all compute what the untyped
// text computes. A parameter declared so predicts and converts nothing.
function sum(a: f64[], n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + f64(a[i] + 0.5);
  return s;
}
function len(a: f64[]): f64 {
  return f64(a.length * 1);
}
function isum(a: i32[], n: i32): i32 {
  let s: i32 = 0;
  for (let i: i32 = 0; i < n; i++) s = i32(s + i32(a[i] | 0));
  return s;
}
function at(a: f64[], i: number): number {
  return a[i] * 2 + 1;
}
function put(a: f64[], i: number, v: f64): void {
  a[i] = v * 2;
}
function bump(a: i32[], i: i32): void {
  a[i] += 3;
}
const dense: f64[] = [1, 2, 3];
const ints: i32[] = [1, 2, 3];
const plain = [1, 2, 3];
const tuple: [number, number, number] = [4, 5, 6];
const strs = ["1", "2", "x"];
const f32 = new Float32Array([1.5, 2.5, 3.5]);
const like = { 0: 7, 1: 8, 2: 9, length: 3 };
const holes = [1, , 3];
for (let k = 0; k < 2; k++) {
  print(sum(dense, 3), sum(plain as f64[], 3), sum(tuple as f64[], 3), sum(f32 as any, 3), sum(like as any, 3), sum(ints as any, 3));
  print(sum(strs as any, 3), sum(holes as any, 3), sum(dense, 5), len(dense), len(plain), len(f32 as any), len(like as any));
  print(isum(ints, 3), isum(dense as any, 3), isum(plain, 3), isum(strs as any, 3));
  print(at(dense, 1), at(dense, 1.5), at(dense, -1), at(dense, 7), at(dense, "2" as any), at(plain, 2), at(f32 as any, 0));
}
put(dense, 0, 10);
put(dense, 3, 11);
put(plain, 0, 12);
put(f32 as any, 1, 13);
put(like as any, 2, 14);
put(dense, 1.5, 15);
print(dense.join(","), plain.join(","), Array.from(f32).join(","), JSON.stringify(like), (dense as any)[1.5]);
bump(ints, 0);
bump(plain, 1);
bump(ints, 2);
print(ints.join(","), plain.join(","));
// A getter or a proxy at an index: the code as written runs it, once.
let got = 0;
const g = [1, 2, 3];
Object.defineProperty(g, "length", { value: 3 });
const p = new Proxy([1, 2, 3], { get(t, k) { got++; return Reflect.get(t, k); } });
print(sum(p as any, 3), got, at(p as any, 1), got);

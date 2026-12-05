// @jit: mulLike, viaFrom
// An array literal made dense where it is made (`fresh.rs`): passed to a module-level function
// whose parameter is declared `f64[]` / `i32[]`, or to a constructor that stores the parameter into
// its `f64[]` field first on the path its constant arguments choose (the SDK's `new Mat4([...],
// true)`). What a program that keeps its annotations computes is the same as JS: the values, -0,
// NaN, ints and doubles, the copy path when the flag is false or missing, a literal of values that
// are no numbers (left ordinary), compiled and interpreted.
class M implements Struct {
  m: f64[];
  constructor(src?: number[] | Float32Array, own?: boolean | number) {
    if (own) { this.m = src as f64[]; return; }
    const s: ArrayLike<number> = src === undefined ? [1, 0, 0, 1] : src;
    this.m = [s[0], s[1], s[2], s[3]];
  }
}
const fromArray = (m: f64[]): M => new M(m, true);
function sum(a: f64[]): number {
  let s = 0;
  for (let i = 0; i < a.length; i++) s += a[i];
  return s;
}
function ints(a: i32[]): string {
  return a.map((x) => x * 2).join(",");
}
function kinds(a: f64[]): string {
  return a.map((x) => typeof x).join(",");
}

function mulLike(a: M, b: M): M {
  const x = a.m, y = b.m;
  const x0: f64 = x[0], x1: f64 = x[1], x2: f64 = x[2], x3: f64 = x[3];
  const y0: f64 = y[0], y1: f64 = y[1], y2: f64 = y[2], y3: f64 = y[3];
  return new M([x0 * y0 + x1 * y2, x0 * y1 + x1 * y3, x2 * y0 + x3 * y2, x2 * y1 + x3 * y3], true);
}
function viaFrom(a: M, k: f64): M {
  const x = a.m;
  const x0: f64 = x[0], x1: f64 = x[1];
  return fromArray([x0 * k, x1 * k, -0 * k, 0 / 0, 1, 2, 3, 4]);
}
let p = new M([1, 2, 3, 4], true);
const q = new M([0.5, -1, 2, 0]);
for (let i = 0; i < 50; i++) p = mulLike(p, q);
print(p.m.join(","), p.m.length);
// Called twice: compiled at its second call (a function with no loop waits for one: docs/jit.md).
viaFrom(new M([3, 4, 0, 0], 1), 0.5);
const v = viaFrom(new M([3, 4, 0, 0], 1), 0.5);
print(v.m.join(","), Object.is(v.m[2], -0), v.m.length, Array.isArray(v.m));
print(new M([1, 2, 3, 4], !0).m.join(","), new M([5, 6, 7, 8], false).m.join(","), new M([9, 9, 9, 9]).m.join(","), new M().m.join(","));
print(new M(new Float32Array([1.5, 2, 3, 4]), 0).m.join(","));
// Literals passed to a declared parameter: numbers of the kind made dense, the rest left as they are.
const t = 2.5;
print(sum([1, 2, t, t * 2, -0]), sum([1, 2, 3]), ints([1, 2, 3]), ints([4, -5, 2147483647]));
print(kinds([1, "2" as any, 3]), kinds([1, undefined as any]), ints([1.5 as any, 2, 3]), kinds([t, 1]));
// The same literals elsewhere stay ordinary arrays.
const plain = [1, 2, 3];
plain[5] = 6;
print(plain.length, plain.join(","));

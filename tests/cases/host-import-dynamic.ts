// @env: TSUN_HOST=1
// @jit: sumAll
// Host imports called where the call cannot be typed: arguments of no number (a string, an
// object's `valueOf`, a symbol, a BigInt, nothing), too few or too many arguments, the function as
// a value (stored, passed, captured by a closure, called through an object, `call` / `apply` /
// `bind`). Each is the plain call of the slot's value: the host converts the arguments, with its
// order, its messages and its rule for a missing one, exactly as the same function taken from an
// object (`host.sum4`). Under node (--bless) `host:test` is the model tests/host/test.mjs.
declare module "host:test" {
  function sum4(id: u32, x: f32, y: f32, z: f32): f64;
  function mul(a: f64, b: f64): f64;
  function twice(x: f64): f64;
  function not(b: boolean): boolean;
}
import { sum4, mul, twice, not } from "host:test";
const show = (f: () => unknown): string => {
  try {
    return String(f());
  } catch (e: any) {
    return `${e.name}: ${e.message}`;
  }
};
const log: string[] = [];
const spy = (name: string, v: number) => ({
  valueOf() {
    log.push(name);
    return v;
  },
});
const any = (v: unknown): any => v;
// Arguments of every kind, each call made twice (a site's first call, then again).
for (const v of [1, -2.5, "3", "x", null, undefined, true, [4], spy("a", 5), Symbol("s"), 10n]) {
  for (let k = 0; k < 2; k++) print(show(() => sum4(any(v), 0.5, 0.25, any(v))), show(() => mul(any(v), 2)), show(() => not(any(v))));
}
// The order of the conversions, and a throw in the middle of them.
print(show(() => sum4(any(spy("p", 1)), any(spy("q", 2)), any(spy("r", 3)), any(spy("s", 4)))), log.join(""));
log.length = 0;
const bad = { valueOf() { throw new Error("no valueOf"); } };
print(show(() => sum4(any(spy("p", 1)), any(bad), any(spy("r", 3)), 0)), log.join(""));
// Too few, too many: the host's rule (`twice` answers 0 for none, `mul` refuses).
print(show(() => any(mul)(1)), show(() => any(mul)()), show(() => any(twice)()), show(() => any(mul)(2, 3, 4)));
// The function as a value: stored, passed, captured, a method, call / apply / bind.
const f = sum4;
const apply4 = (g: (...a: number[]) => number) => g(1, 2, 3, 4);
const later = () => () => mul(3, 4);
const o = { m: mul, k: 2 };
print(f(1, 1, 1, 1), apply4(sum4), later()(), o.m(5, 6), mul.call(null, 2, 8), mul.apply(undefined, [3, 9]), mul.bind(null, 10)(11));
print(typeof sum4, sum4.name, sum4.length, f === sum4, mul === o.m);
// A typed loop whose arguments are typed in one call and dynamic in another.
function sumAll(xs: number[], n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    s = s + mul(f64(i), 2) + f64(mul(xs[i % xs.length], 0.5));
  }
  return s;
}
print(sumAll([1, 2, 3], 30), sumAll([4], 1));

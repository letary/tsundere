// @env: TSUN_HOST=1
// @jit: loop, widths, bools, nans
// Host imports (`import { f } from "host:test"`, tsun-dev's bridge `test`, TSUN_HOST=1) of number
// signatures declared here: each call with typed arguments is one `CallI` (the arguments in typed
// registers, the result typed), in the interpreter and from compiled code (`loop`, `widths`).
// Renamed imports, one function under two names, results of every number type flowing into typed
// code. Under node (--bless) `host:test` is the model tests/host/test.mjs: the expected output.
declare module "host:test" {
  type Level = 2;
  function sum4(id: u32, x: f32, y: f32, z: f32): f64;
  function set4(id: u32, x: f32, y: f32, z: f32): void;
  function set4Leaf(id: u32, x: f32, y: f32, z: f32): void;
  function last4(): number[];
  function mul(a: f64, b: f64): f64;
  function half(x: i32): i32;
  function big(x: u32): u32;
  function idU32(x: u32): u32;
  function idI16(x: i16): i16;
  function idU8(x: u8): u8;
  function idI64(x: i64): i64;
  function idU64(x: u64): u64;
  function idF32(x: f32): f32;
  function flag(x: boolean): boolean;
  function pick(c: boolean, a: f64, b: f64): f64;
  function count(): u32;
  function oddNaN(): f64;
  function not(b: boolean): boolean;
}
import { sum4, set4, set4Leaf, last4, mul as times, mul, half, big, idU32, idI16, idU8, idI64, idU64, idF32, flag, pick, count, oddNaN, not } from "host:test";

// A typed loop: every call a `CallI` with its numbers in typed registers.
function loop(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const x: f64 = f64(i) * 0.25;
    set4(i, x, 1.5, -x);
    s = s + sum4(i, x, 0.5, -1) + times(x, 2) + mul(f64(i), -0.5) + f64(half(i)) + f64(big(i));
  }
  return s;
}
print(loop(100), loop(0), last4().join(" "));
set4Leaf(4294967295, 0.1, 1e40, -0);
print(last4().join(" "));

// Each number type's result, with arguments past its range: what the host's conversion makes.
function widths(v: f64): string {
  const a: f64 = idU32(v);
  const b: i32 = idI16(v);
  const c: i32 = idU8(v);
  const d: f64 = idI64(v);
  const e: f64 = idU64(v);
  const f: f64 = idF32(v);
  return [a, b, c, d, e, f].join(" ");
}
for (const v of [0, -1, 1.9, -1.9, 255.5, 256, 65535, 65536, -32769, 2147483648, 4294967296, 1e10, 2 ** 53, -1e15, 0.1, 3.4028235677973366e38, NaN, Infinity, -Infinity, -0, 1e300, -1e300]) {
  print(widths(f64(v)));
}
// Integers from int32 registers, constants out of an int32's range folded as the host folds them.
const k: i32 = -7;
print(idU32(k), idI16(k), idU8(k), idU32(4294967296 + 5), idI16(1.5), big(-1), half(-7));
// Booleans: any value, ToBoolean.
print(flag(true), flag(false), pick(true, 1, 2), pick(false, 1, 2));
// A counter: no argument.
print(count(), count(), count() + count());
// Booleans from comparisons, in a compiled loop.
function bools(n: i32): string {
  let s: f64 = 0;
  let t = 0;
  for (let i: i32 = 0; i < n; i++) {
    s = s + pick(i % 3 === 0, f64(i), -1);
    if (flag(i > 4)) t++;
    not(i);
  }
  return s + " " + t;
}
print(bools(10), bools(0));
// A NaN with a payload from the host: a number, the one NaN, kept in an array and an object.
function nans(n: i32): string {
  const out: number[] = [];
  for (let i: i32 = 0; i < n; i++) {
    const x: f64 = oddNaN();
    out.push(x, x + 1);
  }
  oddNaN();
  return out.map((v) => typeof v + ":" + v + ":" + Number.isNaN(v)).join(" ") + " " + JSON.stringify({ x: oddNaN() });
}
print(nans(2));

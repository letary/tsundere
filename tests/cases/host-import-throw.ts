// @env: TSUN_HOST=1
// @jit: guarded, deep
// Host imports that throw: their own `Err` (`sqrt`, `fail`), a refusal of an argument, and a
// function that calls back into JS (`call`), which throws through it, caught in compiled typed
// code; a recursion through it deep enough for the stack-overflow RangeError. Under node (--bless)
// `host:test` is the model tests/host/test.mjs.
declare module "host:test" {
  function sqrt(x: f64): f64;
  function fail(x: f64): f64;
  function call(x: f64): f64;
  function mul(a: f64, b: f64): f64;
}
import { sqrt, fail, call, mul } from "host:test";
function guarded(n: i32): string {
  let out = "";
  for (let i: i32 = -2; i < n; i++) {
    try {
      const r: f64 = sqrt(f64(i) * 4) + fail(f64(i));
      out += r + " ";
    } catch (e: any) {
      out += e.name + ":" + e.message + " ";
    }
  }
  try {
    mul(Symbol("s") as any, 2);
  } catch (e: any) {
    out += e.name + ":" + e.message;
  }
  return out;
}
print(guarded(3));
(globalThis as any).handler = (x: number) => {
  if (x < 0) throw new Error("neg " + x);
  return x * 10;
};
function deep(n: i32): string {
  let out = "";
  for (let i: i32 = -1; i < n; i++) {
    try {
      const r: f64 = call(f64(i));
      out += r + " ";
    } catch (e: any) {
      out += "caught " + e.message + " ";
    }
  }
  return out;
}
print(deep(3));
(globalThis as any).handler = (x: number): number => deepest(f64(x) + 1);
function deepest(x: f64): f64 {
  return call(x);
}
try {
  deepest(0);
} catch (e: any) {
  print(e.name);
}
(globalThis as any).handler = (x: number) => x + 0.5;
print(deep(2));

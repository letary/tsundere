// @env: TSUN_HOST=1
// Host imports and counts: results that are garbage at once (text, arrays, instances with typed fields, typed
// arrays), imports captured by closures that outlive their loop, a cycle through a closure that
// holds an import, collections between them. The stats executors end with nothing live. Under node
// (--bless) `host:test` is the model tests/host/test.mjs.
declare module "host:test" {
  function text(a: u32, b: boolean): string;
  function upper(s: string): string;
  function arr3(x: f64): Float32Array;
  function vec(x: f64): unknown;
  function mul(a: f64, b: f64): f64;
}
import { text, upper, arr3, vec, mul } from "host:test";
let n = 0;
const keep: any[] = [];
for (let i = 0; i < 2000; i++) {
  n += text(i, i % 2 === 0).length + upper("ab" + i).length + arr3(i)[1] + (vec(i) as any).y;
  if (i % 500 === 0) keep.push(() => mul(i, 2), text(i, true));
}
print(n, keep.length, keep[0](), keep[2](), keep[1]);
// A cycle: an object holding a closure that holds the object and an import.
for (let i = 0; i < 100; i++) {
  const o: any = { i };
  o.f = () => mul(o.i, 3) + o.f.length;
  o.self = o;
  n += o.f();
}
print(n);
if (typeof (globalThis as any).gc === "function") (globalThis as any).gc();
print(keep.map((k) => (typeof k === "function" ? k() : k)).join(","));

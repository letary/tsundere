// @env: TSUN_HOST=1
// Host imports of each kind of signature but numbers: text (`&str`, `String`), views of typed
// arrays (read, written), a callback, an optional parameter, a boolean, results that are an array,
// a typed array, an instance with typed fields (an object of its fields, then the class with typed fields the script names), text;
// and a function the host declares no signature for, imported with none declared. Under node
// (--bless) `host:test` is the model tests/host/test.mjs.
declare module "host:test" {
  function len(s: string): u32;
  function upper(s: string): string;
  function sumf(xs: Float32Array): f64;
  function fill(xs: Float32Array, v: f32): void;
  function apply(f: (x: f64) => f64, x: f64): f64;
  function orZero(x?: f64): f64;
  function text(a: u32, b: boolean): string;
  function vec(x: f64): V3;
  function arr3(x: f64): Float32Array;
  function structClass(c: unknown): void;
  function last4(): number[];
  function set4(id: u32, x: f32, y: f32, z: f32): void;
}
import { len, upper, sumf, fill, apply, orZero, text, vec, arr3, structClass, last4, set4 } from "host:test";
import { loose } from "host:test";
class V3 {
  x: f64 = 0;
  y: f64 = 0;
  z: f64 = 0;
  constructor(x: number, y: number, z: number) {
    this.x = x;
    this.y = y;
    this.z = z;
  }
}
const show = (f: () => unknown): string => {
  try {
    const v = f();
    return typeof v === "object" && v !== null ? JSON.stringify(v) : String(v);
  } catch (e: any) {
    return `${e.name}: ${e.message}`;
  }
};
const any = (v: unknown): any => v;
print(len("héllo"), len(""), upper("abc"), show(() => len(any(Symbol("s")))), len(any(12345)), upper(any({ toString: () => "obj" })));
const xs = new Float32Array([1.5, 2.25, -1]);
print(sumf(xs), show(() => sumf(any([1, 2]))), show(() => sumf(any(new Float64Array(2)))));
fill(xs, 0.1);
print(Array.from(xs).join(","), sumf(new Float32Array(0)));
print(apply((v) => v * 3, 2), show(() => apply(any(5), 1)), show(() => apply(() => { throw new Error("cb"); }, 1)));
print(orZero(), orZero(undefined), orZero(null as any), orZero(4.5), show(() => orZero(any("2"))));
print(text(7, true), text(any(-1), any("")), text(any(2 ** 32 + 3), any({})));
print(show(() => vec(1.1)), show(() => Array.from(arr3(0.1))), show(() => arr3(2).constructor.name));
structClass(V3);
const v = vec(3);
print(JSON.stringify(v), v instanceof V3);
set4(1, 2, 3, 4);
print(last4().join(" "), Array.isArray(last4()));
print(loose(), loose(1, 2, 3), typeof loose);

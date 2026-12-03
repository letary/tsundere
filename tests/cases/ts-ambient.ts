// TypeScript ambient declarations and overload signatures create nothing at run time, so they
// shadow nothing: after `declare function f64(...)` (what makes tsc accept the gates) `f64` is
// still the gate, after `declare const print` still the builtin.
declare function f64(x: number): number;
declare function i32(x: number): number;
declare const print: (...a: any[]) => void;
declare let elsewhere: number;
declare namespace Ambient {
  const x: number;
}
function half(x: number): f64 {
  return f64(x) / 2;
}
function same(x: number): number;
function same(x: string): string;
function same(x: any): any {
  return x;
}
print(half(3), i32(7.9), same(4), same("s"));

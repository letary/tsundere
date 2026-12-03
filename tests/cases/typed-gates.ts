// The gates f64(x) / i32(x) on dynamic values, widening i32 -> f64, literals adapting to a typed
// place. In JS the gates are `+x` and `x | 0`.
function gateF(x: number): f64 {
  return f64(x);
}
function gateI(x: number): i32 {
  return i32(x);
}
print(gateF(3), gateF(2.5), gateF(-0) === 0, 1 / gateF(-0), gateF(2147483648), gateF(1 / 0));
print(gateI(3), gateI(2.9), gateI(-2.9), gateI(2147483648), gateI(4294967297), gateI(-2147483649));
print(gateI(1e10), gateI(1e20), gateI(-1e15), gateI(0 / 0), gateI(1 / 0), gateI(-0) === 0);
const dyn: number[] = [1, 2.5, -3, 1e9, 3e9];
let sumF: f64 = 0;
let sumI: i32 = 0;
for (let i: i32 = 0; i < 5; i++) {
  sumF = sumF + f64(dyn[i]);
  sumI = i32(sumI + i32(dyn[i]));
}
print(sumF, sumI);
// widening and literals
function widen(a: i32, b: i32): f64 {
  const d: f64 = a;
  return d / b;
}
print(widen(7, 2), widen(-7, 2), widen(1, 3), widen(2147483647, -1), widen(-2147483648, -1));
function literals(): f64 {
  const one: f64 = 1;
  const half: f64 = 0.5;
  const negzero: f64 = -0;
  const n: i32 = -5;
  return one + half + n + 1 / negzero;
}
print(literals());
const k: i32 = 7;
const kf: f64 = 7;
print(k, kf, k === kf, k / 2, kf / 2);
// a gate around ?: and && (dynamic in typed code)
function pick(c: number, a: i32, b: i32): i32 {
  return i32(c ? a : b);
}
function guard(c: number, a: f64): f64 {
  return f64(c && a);
}
print(pick(1, 10, 20), pick(0, 10, 20), guard(1, 2.5), guard(0, 2.5));

// Typed functions calling typed functions, typed recursion, typed results flowing into dynamic
// code and dynamic values gated into typed calls.
function sq(x: f64): f64 {
  return x * x;
}
function norm(x: f64, y: f64, z: f64): f64 {
  return f64(Math.sqrt(sq(x) + sq(y) + sq(z)));
}
function fib(n: i32): i32 {
  if (n < 2) return n;
  return i32(fib(i32(n - 1)) + fib(i32(n - 2)));
}
function fibf(n: i32): f64 {
  if (n < 2) return n;
  return fibf(i32(n - 1)) + fibf(i32(n - 2));
}
print(sq(3), sq(1.5), norm(1, 2, 2), norm(3, 4, 12), fib(20), fibf(30));
function sign(x: f64): i32 {
  if (x > 0) return 1;
  if (x < 0) return -1;
  return 0;
}
function clamp(x: f64, lo: f64, hi: f64): f64 {
  if (x < lo) return lo;
  else if (x > hi) return hi;
  else return x;
}
print(sign(-2.5), sign(0), sign(7), sign(0 / 0), clamp(5, 0, 1), clamp(-5, 0, 1), clamp(0.5, 0, 1));
// i32 arguments widen to f64 parameters; literals adapt
function mix(a: i32, b: f64): f64 {
  return a * b + sq(a) + sq(b);
}
print(mix(2, 0.5), mix(-3, 3), mix(65536, 0.5), mix(-2147483648, 0) === 4611686018427387904);
// a typed result used by dynamic code, dynamic values gated in
const values = [1, 2, 3, 4.5];
let total = 0;
for (let i = 0; i < values.length; i++) total = total + sq(f64(values[i])) + fib(i32(values[i] * 3));
print(total);
// typed functions with typed locals, nested ifs and an early return in a loop
function firstOver(limit: f64): i32 {
  let x: f64 = 1;
  for (let i: i32 = 0; i < 1000; i++) {
    x = x * 1.1;
    if (x > limit) return i;
  }
  return -1;
}
print(firstOver(2), firstOver(1000), firstOver(1e300));

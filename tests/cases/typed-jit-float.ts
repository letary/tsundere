// @jit: leibniz, sumSquares, integrate, countBelow, fmods, divs, negzero, negint, nanCompare, mixedCmp
// Leaf typed functions that are pure f64 / i32 loops (the shape the JIT compiles): int counters
// mixed with float accumulators, comparisons with NaN, fmod, division by zero, -0 results.
function leibniz(n: i32): f64 {
  let s: f64 = 0;
  let sign: f64 = 1;
  for (let i: i32 = 0; i < n; i++) {
    s = s + sign / (2 * i + 1);
    sign = sign * -1;
  }
  return 4 * s;
}
function sumSquares(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 1; i < n; i++) s = s + i * i;
  return s;
}
function integrate(n: i32): f64 {
  const h: f64 = 1 / n;
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    const x: f64 = (i + 0.5) * h;
    s = s + x * x * h;
  }
  return s;
}
print(leibniz(1000), sumSquares(1000), integrate(1000));
function countBelow(limit: f64, step: f64): i32 {
  let n: i32 = 0;
  let x: f64 = 0;
  while (x < limit) {
    x = x + step;
    n = i32(n + 1);
    if (n > 100) return -1;
  }
  return n;
}
print(countBelow(1, 0.1), countBelow(0 / 0, 1), countBelow(-1, 1), countBelow(1 / 0, 1));
function fmods(x: f64, y: f64): f64 {
  return (x % y) * 1000 + ((0 - x) % y);
}
print(fmods(7.5, 2), fmods(-7.5, 2), fmods(5, 0), fmods(1 / 0, 3), fmods(3, 1 / 0));
function divs(x: f64): f64 {
  return 1 / x;
}
print(divs(0), divs(-0), divs(0 * -1), divs(-0 * -1), divs(1 / 0), divs(-4));
function negzero(x: f64): f64 {
  const z: f64 = x * 0;
  return 1 / z;
}
function negint(i: i32): f64 {
  return 1 / -i;
}
print(negzero(-3), negzero(3), negint(0), negint(1), -negint(0));
function nanCompare(x: f64): i32 {
  let r: i32 = 0;
  if (x < 1) r = r | 1;
  if (x > 1) r = r | 2;
  if (x <= 1) r = r | 4;
  if (x >= 1) r = r | 8;
  if (x === x) r = r | 16;
  if (x !== x) r = r | 32;
  if (!(x < 1)) r = r | 64;
  return r;
}
print(nanCompare(0 / 0), nanCompare(0), nanCompare(1), nanCompare(2));
function mixedCmp(i: i32, x: f64): i32 {
  let r: i32 = 0;
  if (i < x) r = r | 1;
  if (i === x) r = r | 2;
  if (i < 2.5) r = r | 4;
  if (i > -0.5) r = r | 8;
  if (x === 3) r = r | 16;
  return r;
}
print(mixedCmp(2, 2.5), mixedCmp(3, 3), mixedCmp(-1, -1.5), mixedCmp(2147483647, 2147483647.5));

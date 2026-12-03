// The wrapping forms i32(a + b), i32(a - b), i32(a * b) are exactly `(a op b) | 0`: a product
// beyond 2^53 is rounded as a double before it wraps, so it is not the low 32 bits of the exact
// product.
function add(a: i32, b: i32): i32 {
  return i32(a + b);
}
function sub(a: i32, b: i32): i32 {
  return i32(a - b);
}
function mul(a: i32, b: i32): i32 {
  return i32(a * b);
}
const MAX: i32 = 2147483647;
const MIN: i32 = -2147483648;
print(add(MAX, 1), add(MIN, -1), add(MAX, MAX), add(MIN, MIN), add(MAX, MIN), add(-1, 1));
print(sub(MIN, 1), sub(MAX, -1), sub(0, MIN), sub(MIN, MAX), sub(-1, MAX));
print(mul(MIN, -1), mul(MIN, MIN), mul(MAX, MAX), mul(MAX, MIN), mul(-1, -1), mul(MIN, 1));
print(mul(65536, 65536), mul(65537, 65537), mul(46341, 46341), mul(-46341, 46341));
// products above 2^53, where rounding first matters
print(mul(123456789, 987654321), mul(2000000011, 2000000033), mul(-1999999973, 2147483629));
print(mul(94906267, 94906267), mul(94906265, 94906267), mul(1, 0), 1 / mul(-1, 0));
// with literals on either side
function lit(a: i32): i32 {
  return i32(i32(a * 31) + i32(7 - a)) ^ i32(a * -1);
}
print(lit(0), lit(MAX), lit(MIN), lit(69273666), lit(-123456));
// a 32-bit hash over a loop, as C would compute it
function hash(n: i32): i32 {
  let h: i32 = 17;
  for (let i: i32 = 0; i < n; i++) {
    h = i32(i32(h * 31) + i);
    h = h ^ (h >> 13);
    h = i32(h * 1540483477);
  }
  return h;
}
print(hash(0), hash(1), hash(10), hash(1000));
// the gate on a typed f64 wraps like `| 0`
function toI(x: f64): i32 {
  return i32(x);
}
print(toI(2147483648.5), toI(-2147483649), toI(4294967296 * 3 + 5), toI(1e18), toI(-1e19), toI(0.999));

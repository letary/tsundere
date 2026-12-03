// @jit: mixBits, mixXor, shifts, sra, quot, rem, countDown, eqs, ushr
// Leaf typed i32 functions (the JIT's integer shapes): bitwise mixing, shifts by counts past 31,
// arithmetic shifts of negatives, i32 / i32 as a double, % (a double op in typed code), loops
// that count down, == on ints.
function mixBits(n: i32): i32 {
  let s: i32 = 0;
  for (let i: i32 = 0; i < n; i++) s = i32(s + (i ^ (i >> 3))) & 0xffff;
  return s;
}
function mixXor(n: i32): i32 {
  let s: i32 = 0;
  for (let i: i32 = 0; i < n; i++) s = (s ^ (i << 3) ^ (i >> 2)) & 0xfffff;
  return s;
}
print(mixBits(0), mixBits(1000), mixBits(100000), mixXor(1000), mixXor(100001));
function shifts(x: i32, k: i32, k2: i32): i32 {
  return (x << k) ^ (x >> k) ^ (x << k2) ^ (x >> k2);
}
print(shifts(1, 0, 32), shifts(1, 31, 63), shifts(-1, 1, 33), shifts(-2147483648, 31, -1), shifts(12345, 37, 64));
print(shifts(-12345, -1, -33), shifts(7, 100, 2147483647), shifts(0x40000000, 1, 0));
function sra(x: i32): f64 {
  return (x >> 1) + (x >> 31) * 1000;
}
print(sra(-1), sra(-2), sra(-2147483648), sra(2147483647), sra(7));
function quot(a: i32, b: i32): f64 {
  return a / b;
}
print(quot(7, 2), quot(-7, 2), quot(1, 0), quot(-1, 0), quot(0, 0), 1 / quot(0, -5), quot(-2147483648, -1));
function rem(a: i32, b: i32): f64 {
  return a % b;
}
print(rem(7, 3), rem(-7, 3), rem(7, -3), rem(5, 0), 1 / rem(-6, 3), rem(-2147483648, -1), rem(2147483647, 2));
function countDown(n: i32): i32 {
  let c: i32 = 0;
  for (let i: i32 = n; i > 0; i--) {
    if ((i & 1) === 0) continue;
    c = c ^ i;
  }
  return c;
}
print(countDown(0), countDown(10), countDown(1000001));
function eqs(a: i32, b: i32): i32 {
  let r: i32 = 0;
  if (a === b) r = r | 1;
  if (a !== b) r = r | 2;
  if (a === 0) r = r | 4;
  if (a < b) r = r | 8;
  if (a <= b) r = r | 16;
  if (a >= -2147483648) r = r | 32;
  return r;
}
print(eqs(1, 1), eqs(0, 5), eqs(-2147483648, 2147483647), eqs(5, -5));
function ushr(x: i32, k: i32): f64 {
  return x >>> k;
}
print(ushr(-1, 0), ushr(-1, 1), ushr(-1, 32), ushr(-8, 1), ushr(8, 33), ushr(-2147483648, 31));

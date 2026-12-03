// Typed locals captured by closures (a typed cell starts as a zero of its type), compound
// assignment on typed locals of both types, typed module-level variables.
function doubling(n: i32): f64 {
  let x: f64 = 1;
  const twice = () => {
    x = x * 2;
  };
  for (let i: i32 = n; i > 0; i--) twice();
  return x;
}
print(doubling(0), doubling(10), doubling(1024));
function counting(n: i32): i32 {
  let count: i32 = 0;
  const inc = () => {
    count = i32(count + 1);
  };
  for (let i: i32 = 0; i < n; i++) inc();
  const read = () => count;
  return i32(read() * 2);
}
print(counting(0), counting(21));
// compound assignment, f64
function fcompound(): f64 {
  let x: f64 = 10;
  x += 2.5;
  x -= 0.5;
  x *= 3;
  x /= 4;
  x %= 5;
  x++;
  x--;
  x++;
  return x;
}
print(fcompound());
// compound assignment, i32: the bitwise ones stay i32
function icompound(): i32 {
  let s: i32 = 0x0f0f;
  s &= 0xff;
  s |= 0x300;
  s ^= 0x101;
  s <<= 4;
  s >>= 2;
  s = i32(s + 1);
  s = i32(s * -3);
  s <<= 31;
  return s;
}
print(icompound());
// typed module-level variables (slots)
let gf: f64 = 0.25;
let gi: i32 = 3;
function readGlobals(): f64 {
  return gf * gi;
}
gf *= 4;
gi = i32(gi * gi);
print(readGlobals(), gf, gi);
// a typed captured value read by a closure created before it is assigned
function early(): f64 {
  let v: f64 = 2;
  const get = () => v;
  const a: f64 = f64(get());
  v = 3.5;
  return a * 10 + f64(get());
}
print(early());

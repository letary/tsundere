// @jit: clamp, steps
// `?:` and the comma expression in typed code, the forms a minifier makes of `if (c) return a;
// return b;` and of the statements before a `return`: `?:` flows into a typed place branch by
// branch and is typed as an operand when both branches are; a comma expression is its last part.
function clamp(x: f64, lo: f64, hi: f64): f64 {
  return x < lo ? lo : x > hi ? hi : x;
}
function pick(c: i32, a: i32, b: f64): f64 {
  return c > 0 ? a : b;
}
function sign(c: i32): i32 {
  return c > 0 ? 1 : -1;
}
function steps(n: i32): i32 {
  let h: i32 = n;
  return h = i32(h * 3), h = i32(h ^ (h >> 2)), h & 255;
}
function half(c: i32, x: f64): f64 {
  const y: f64 = (c > 0 ? x : 2 * x) * 0.5;
  const k: i32 = (c > 0 ? c : 7) & 3;
  return y + k;
}
let calls = 0;
function counted(): f64 {
  calls++;
  return 2.5;
}
function sum(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + (i % 2 === 0 ? clamp(i, 0, 10) : (calls = calls * 1, counted()));
  return s;
}
print(clamp(-1, 0, 1), clamp(0.5, 0, 1), clamp(3, 0, 1), pick(1, 7, 2.5), pick(0, 7, 2.5));
print(sign(5), sign(-5), steps(12345), steps(-7), half(1, 3), half(0, 3), sum(40), calls);
const neg: f64 = calls > 0 ? -0 : 1;
print(1 / neg);

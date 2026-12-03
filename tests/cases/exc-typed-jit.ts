// @jit: sumSafe, checked, withCleanup, loopCatch, gate, finallyNormal, typedRethrow
// Typed functions with try under the JIT: the body runs compiled, an exception inside (a call
// that throws, a gate on a non-number, a throw statement) leaves to the interpreter, which
// unwinds; the handler code runs interpreted. Also a typed function that throws, a finally on
// the normal path of compiled code, and a typed result through a finally.
function risky(x) {
  if (x > 900) throw new RangeError("too big " + x);
  return x * 2;
}
function sumSafe(n: i32): f64 {
  let s: f64 = 0.5;
  try {
    for (let i: i32 = 0; i < n; i++) {
      s = s + i * 0.25;
      if ((i & 127) === 127) s = s + f64(risky(i));
    }
  } catch (e) {
    s = -s;
  }
  return s;
}
print(sumSafe(0), sumSafe(50), sumSafe(500), sumSafe(1000));
function checked(x: f64): f64 {
  if (x < 0) throw new RangeError("negative");
  let r: f64 = x;
  for (let i: i32 = 0; i < 3; i++) r = r * 0.5 + 1;
  return r;
}
let errors = 0;
let total: f64 = 0;
for (let i: i32 = -3; i < 4; i++) {
  try {
    total = total + checked(i);
  } catch (e) {
    errors++;
  }
}
print(total, errors);
let cleanups = 0;
function withCleanup(n: i32): f64 {
  let acc: f64 = 0;
  try {
    for (let i: i32 = 0; i < n; i++) acc = acc + i;
    return acc;
  } finally {
    cleanups++;
  }
}
print(withCleanup(10), withCleanup(0), cleanups);
function loopCatch(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    try {
      s = s + i;
      if (i === 5) throw i;
    } catch (e) {
      s = s + f64(e) * 1000;
    }
  }
  return s;
}
print(loopCatch(3), loopCatch(10), loopCatch(100));
function gate(x: number): f64 {
  try {
    const v: f64 = f64(x);
    return v * 2;
  } catch (e) {
    return -1;
  }
}
print(gate(2), gate(2.5), gate(-0) === 0);
function finallyNormal(n: i32): i32 {
  let k: i32 = 0;
  try {
    for (let i: i32 = 0; i < n; i++) k = k ^ i;
  } finally {
    k = k | 256;
  }
  return k;
}
print(finallyNormal(0), finallyNormal(7), finallyNormal(1000));
function typedRethrow(n: i32): f64 {
  let s: f64 = 0;
  try {
    for (let i: i32 = 0; i < n; i++) {
      try {
        s = s + i;
        if (i === 3) throw "three";
      } catch (e) {
        s = s * 2;
        throw e;
      }
    }
  } catch (e) {
    s = s + 0.5;
  }
  return s;
}
print(typedRethrow(2), typedRethrow(10));

// @jit: closures, counters, adders
// Compiled code leaves where a typed loop creates a closure: one that captures nothing, and ones
// that capture a typed variable of the loop body (a fresh cell per iteration, made by the
// interpreter after the exit).
function closures(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    s = s * 0.5 + i;
    const f = (x) => x * 2 + 1;
    s = s + f64(f(s));
  }
  return s;
}
print(closures(0), closures(1), closures(12));
function counters(n: i32): f64 {
  let base: f64 = 0;
  for (let i: i32 = 0; i < 5; i++) base = base + i;
  let total: f64 = 0;
  const bumps = [];
  for (let i: i32 = 0; i < n; i++) {
    let c: f64 = base + i;
    const bump = () => {
      c = c + 1;
      return c;
    };
    bump();
    bumps.push(bump);
    total = total + f64(bump());
  }
  for (let i: i32 = 0; i < n; i++) total = total + f64(bumps[i]()) * 0.5;
  return total;
}
print(counters(0), counters(1), counters(7));
// closures made in a typed loop, called later
function adders(n: i32): f64 {
  let warm: f64 = 0;
  for (let i: i32 = 0; i < 10; i++) warm = warm + i;
  const fs = [];
  for (let i: i32 = 0; i < n; i++) {
    const k: f64 = i * 1.5 + warm;
    fs.push((x) => x + k);
  }
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + f64(fs[i](i));
  return s;
}
print(adders(0), adders(1), adders(6));

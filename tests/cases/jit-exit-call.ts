// @jit: sumCalls, outerInner, hashTrail, arms
// Compiled code leaves at a call: typed loops whose body calls an untyped function. The
// interpreter finishes the activation from the call on, with the registers compiled code wrote
// (ints, doubles, a loop counter) stored to the frame.
function tally(x) {
  return x * 2 + 1;
}
function sumCalls(n: i32): f64 {
  let s: f64 = 0.5;
  let k: i32 = 7;
  for (let i: i32 = 0; i < n; i++) {
    k = i32(k * 31) ^ i;
    s = s + f64(tally(i)) + (k & 15);
  }
  return s;
}
print(sumCalls(0), sumCalls(1), sumCalls(10), sumCalls(1000));
// a typed inner loop runs first; the call comes once per outer step
function outerInner(n: i32): f64 {
  let total: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    let acc: f64 = 0;
    for (let j: i32 = 0; j < 50; j++) acc = acc + j * 0.25 + i;
    total = total + f64(tally(acc));
  }
  return total;
}
print(outerInner(0), outerInner(1), outerInner(20));
// a call whose result is dropped, between typed statements that read what came before it
const seen: number[] = [];
function hashTrail(n: i32): i32 {
  let h: i32 = 17;
  for (let i: i32 = 0; i < n; i++) {
    h = i32(i32(h * 31) + i);
    seen.push(h & 255);
    h = h ^ (h >> 7);
  }
  return h;
}
print(hashTrail(0), hashTrail(5), hashTrail(300), seen.length, seen[0], seen[304]);
// calls on both arms of a typed branch
function arms(n: i32): f64 {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) {
    if ((i & 1) === 0) s = s + f64(tally(s));
    else s = s - f64(tally(i)) * 0.5;
  }
  return s;
}
print(arms(1), arms(2), arms(9));

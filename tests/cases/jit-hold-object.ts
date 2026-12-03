// @jit: hold, detach, swap, passThrough
// Typed functions hold objects in registers they wrote (moves of parameters) across typed loops
// and return one of them: the result is a reference of its own. The stats executors check that
// the counts balance, also when compiled code leaves in the middle (fuel).
function hold(o: { v: number }, n: i32): { v: number } {
  const keep = o;
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + i * 0.5;
  return keep;
}
let total = 0;
const shared = { v: 3 };
for (let i = 0; i < 2000; i++) {
  const o = { v: i };
  total = total + hold(o, i32(i % 7)).v + hold(shared, 2).v;
  hold({ v: 1 }, 1);
}
print(total, hold({ v: 42 }, 5).v, hold(shared, 0) === shared);
// the parameter is overwritten after the copy: an exit stores both, the copy's count first
function detach(o, n: i32) {
  const keep = o;
  o = null;
  let s: i32 = 0;
  for (let i: i32 = 0; i < n; i++) s = s ^ i;
  return keep;
}
let d = 0;
for (let i = 0; i < 1000; i++) d = d + detach({ v: i }, 3).v;
print(d, detach([5, 6], 2)[1], detach(null, 1));
// objects swapped between registers every iteration
function swap(a: number[], b: number[], n: i32): number[] {
  let x = a;
  let y = b;
  for (let i: i32 = 0; i < n; i++) {
    const t = x;
    x = y;
    y = t;
  }
  return x;
}
let w = 0;
for (let i = 0; i < 500; i++) w = w + swap([1], [2, 3], i32(i % 5)).length;
print(w, swap([7], [8], 3)[0], swap([7], [8], 4)[0]);
// the result is a parameter the function never touched (the frame holds it)
function passThrough(o, n: i32) {
  let s: f64 = 0;
  for (let i: i32 = 0; i < n; i++) s = s + 1;
  return o;
}
let p = 0;
for (let i = 0; i < 1000; i++) p = p + passThrough({ v: 2 }, 4).v;
print(p);

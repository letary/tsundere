// @error: is an i32 and this step can overflow
// A destructuring assignment in a loop body counts as a write to the counter (to every name):
// the step is no longer proven, so it can overflow.
function f(n: i32): f64 {
  let s: f64 = 0;
  let t = 0;
  for (let i: i32 = 0; i < n; i++) {
    [t] = [i];
    s = s + 1;
  }
  return s + t;
}
print(f(3));

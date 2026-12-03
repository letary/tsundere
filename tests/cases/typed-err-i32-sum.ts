// @error: i32 + i32 is an f64 (it can overflow): write i32(a + b)
// i32 arithmetic is f64 unless wrapped.
function f(a: i32, b: i32): i32 {
  return a + b;
}

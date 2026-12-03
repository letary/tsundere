// @error: is i32, but this value is an f64: convert it with i32(x)
// An f64 does not narrow to i32 implicitly.
function f(x: f64): i32 {
  const y: i32 = x;
  return y;
}

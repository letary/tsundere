// @error: is f64, but this value is dynamic: convert it with f64(x)
// ?: flows into a typed place branch by branch: a dynamic branch needs a gate.
function f(c: i32, a: f64, b: unknown): f64 {
  return c > 0 ? a : b;
}

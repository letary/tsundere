// @error: is f64, but this value is dynamic: convert it with f64(x)
// A dynamic value cannot flow into an f64 without the gate.
function f(x: number): f64 {
  return x;
}

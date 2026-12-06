// @error: is f64, but this value is dynamic: convert it with f64(x)
// A dynamic value cannot flow into an f64 without the gate (one declared `number` converts by its
// declaration: number-hints.ts).
function f(x: unknown): f64 {
  return x;
}

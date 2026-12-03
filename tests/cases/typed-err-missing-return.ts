// @error: can reach its end without a `return`
// Every path of a typed function returns.
function f(x: f64): f64 {
  if (x > 0) return x;
}

// @error: without a spread
// A typed function called with a spread: it trusts its arguments to be exactly its parameters.
function f(a: f64, b: f64): f64 {
  return a + b;
}
print(f(...[1, 2]));

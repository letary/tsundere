// @error: `x` is f64: it cannot be the target of a destructuring pattern
// An f64 variable as the target of an array pattern: nothing proves the element is an f64.
function f(xs: number[]): f64 {
  let x: f64 = 0;
  [x] = xs;
  return x;
}
print(f([1]));

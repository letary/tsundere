// @error: `x` is f64: it cannot be the target of a destructuring pattern or of a loop head
// An f64 variable as the head of a for..of: nothing proves the type of what it yields.
function f(xs: number[]): f64 {
  let x: f64 = 0;
  for (x of xs) {
  }
  return x;
}
print(f([1]));

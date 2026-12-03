// @error: `x` is f64: `||=` cannot assign it
// A logical assignment to a typed variable: the value it may store is dynamic.
function f(): f64 {
  let x: f64 = 0;
  x ||= 2.5;
  return x;
}
print(f());

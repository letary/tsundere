// @error: is f64, but this value is dynamic: convert it with f64(x)
// A call through a bound function, `call` or `apply` is dynamic.
function g(a) {
  return a;
}
const h = g.bind(null);
const x: f64 = h(1);

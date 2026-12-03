// @error: is f64, but this value is dynamic: convert it with f64(x)
// The result of `new` is dynamic.
function F() {}
const x: f64 = new F();

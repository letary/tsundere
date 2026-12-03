// @error: is f64, but this value is dynamic: convert it with f64(x)
// A field read from a class instance is dynamic: a typed place needs a gate.
class V {
  x = 1.5;
}
function f(): f64 {
  const v = new V();
  const y: f64 = v.x;
  return y;
}

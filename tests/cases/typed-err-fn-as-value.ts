// @error: it can only be called directly by name
// A typed function trusts its arguments, so it is never a value.
function sq(x: f64): f64 {
  return x * x;
}
const g = sq;

// @error: a parameter with a default value or a rest parameter cannot be f64 / i32
// A constructor's typed parameters are gates, as a method's: plain parameters only.
class V {
  constructor(x: f64 = 1) {}
}

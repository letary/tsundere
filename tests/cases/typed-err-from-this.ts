// @error: is f64, but this value is dynamic: convert it with f64(x)
// `this` and what is read through it are dynamic, also in a method.
class V {
  x = 1.5;
  m() {
    const y: f64 = this.x;
    return y;
  }
}

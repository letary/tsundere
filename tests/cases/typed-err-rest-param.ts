// @error: a parameter with a default value or a rest parameter cannot be f64 / i32
// A rest parameter typed i32.
function f(...xs: i32) {
  return xs;
}
print(f(1));

// @error: a parameter with a default value or a rest parameter cannot be f64 / i32
// A typed parameter with a default (in a function that is otherwise untyped).
function f(x: f64 = 1) {
  return x;
}
print(f(2));

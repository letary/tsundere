// @error: a `var` cannot be f64 / i32
// A typed `var`: it is undefined until its initialiser runs, which an inner function can see.
function f(): f64 {
  const early = () => v;
  var v: f64 = 1.5;
  return v;
}
print(f());

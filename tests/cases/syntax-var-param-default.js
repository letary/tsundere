// @error: a `var` named like the parameter `b` of a function with defaults, patterns or a rest parameter is not supported
// With a parameter list that is not plain, JS gives a `var` of a parameter's name a binding of
// its own: `g` keeps the parameter (1) while the body's `b` becomes 2. Rejected rather than
// sharing one binding.
function f(b = 1, g = () => b) {
  var b = 2;
  return g() + b;
}
print(f());

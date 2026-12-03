// @error: `n` is i32: a `var` cannot write it
// A `var` with the name of a typed parameter is that parameter: its initialiser would write it
// unchecked.
function f(n: i32): i32 {
  var n = 5.5;
  return n;
}
print(f(1));

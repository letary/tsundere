// @error: Declaration is not allowed
// Strict code declares a function only at the top level or in a block: as the body of an `if`
// it is a SyntaxError (it used to be dropped silently, so `f()` called the first one).
function f() {
  return 1;
}
if (true) function f() { return 2; }
print(f());

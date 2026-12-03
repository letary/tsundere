// At the top level of a function body a function declaration may redeclare a parameter or
// another function declaration: the later one wins, also before it. Module-level declarations
// may shadow the builtin globals.
function outer(h) {
  const before = g();
  function g() {
    return "first";
  }
  function g() {
    return "second";
  }
  function h() {
    return "the function";
  }
  return before + " " + g() + " " + h();
}
print(outer("the parameter"));
const Math = { max: (a, b) => "shadowed " + a + b };
print(Math.max(1, 2));

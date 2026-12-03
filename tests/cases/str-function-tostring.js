// @skip: ToString of a function is a fixed text, "function () { [native code] }": the VM does not keep the source text JS gives (all executors)
// ToString of a function is its source text (print, concatenation, a template literal).
print(function f(x) { return x; });
print("" + ((a, b) => a + b));
function named() {
  return 1;
}
print(`${named}`);

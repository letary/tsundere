// @uncaught: Uncaught TypeError: f64(x): x is not a number
// @jit: half
// A gate converts a value that is not a number as `+x` does (exc-gate-non-number): compiled code
// leaves to the interpreter, which converts. Here the conversion raises (the value's valueOf
// throws), and nothing catches it; node, the oracle, ends the same way.
function half(x: number): f64 {
  const v: f64 = f64(x);
  return v / 2;
}
print(half(3));
const notANumber = {
  valueOf: function () {
    throw new TypeError("f64(x): x is not a number");
  },
};
print(half(notANumber));

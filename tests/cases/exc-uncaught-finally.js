// @uncaught: Uncaught RangeError: r
// A finally runs before the exception leaves the program, and its own handlers do not catch it.
function f() {
  try {
    throw new RangeError("r");
  } finally {
    print("cleanup");
  }
}
try {
  print("not here");
} catch (e) {
  print("nor here");
}
f();

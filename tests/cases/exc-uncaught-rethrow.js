// @uncaught: Uncaught Error: again (was 1)
// A catch clause that throws a new error, which no handler catches.
try {
  throw 1;
} catch (e) {
  throw new Error("again (was " + e + ")");
}

// @error: a typed declaration directly in a `case` clause is not supported
// A typed binding has no "not yet" value for a clause that is jumped over to read.
function f(x: f64): f64 {
  switch (x) {
    case 1:
      let y: f64 = 1;
      return y;
  }
  return 0;
}
print(f(1));

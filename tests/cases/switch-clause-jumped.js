// @engine: a `case` that jumps past a clause's declaration and reads its binding reads undefined
// here; JS throws a ReferenceError there (the binding is in its dead zone).
function f(x) {
  switch (x) {
    case 1:
      let y = 1;
    case 2:
      return y;
  }
}
console.log(f(1), f(2));

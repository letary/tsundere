// @error: `n` is i32: it cannot be the target of a destructuring pattern
// An i32 variable as the target of an object pattern.
function f(o: { n: number }): i32 {
  let n: i32 = 0;
  ({ n } = o);
  return n;
}
print(f({ n: 1 }));

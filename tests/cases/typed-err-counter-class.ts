// @error: is an i32 and this step can overflow
// A class body in the loop that writes the counter (here a field initialiser) captures it: the
// step is no longer proven, so it can overflow.
function f(n: i32): i32 {
  let c: i32 = 0;
  for (let i: i32 = 0; i < n; i++) {
    class K {
      x = (i = n);
    }
    if (c > 0) new K();
    c = i32(c + 1);
  }
  return c;
}
print(f(3));

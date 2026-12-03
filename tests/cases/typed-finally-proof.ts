// A loop in a `finally` is compiled once per copy of the block. The loop-counter proof holds for
// one compilation only: the copy at the second `return` must not reuse it (nor see the inner
// `n`, which is dynamic and past the i32 range), or `i++` steps past 2^31 - 1 unchecked.
function f(c: number, d: number): f64 {
  let i: i32 = 2147483640;
  let n: i32 = 2147483647;
  try {
    if (c === 1) {
      return 1.5;
    }
    {
      let n = 2147483650;
      if (d === 1) {
        return 2.5;
      }
    }
  } finally {
    while (i < n) {
      i++;
    }
    print(i);
  }
  return 0.5;
}
print(f(0, 1));
print(f(1, 0));
print(f(0, 0));

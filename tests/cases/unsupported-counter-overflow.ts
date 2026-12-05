// @engine: an `i32` loop counter that steps past 2^31 - 1 is a RangeError here, where node's number goes on.
// The compiler proves a counter tested against a `length` stays an int32 (compile/counter.rs):
// an array's, a typed array's and a string's are below 2^31, but another object's is what the
// program says. Its step out of the int32 range throws at the step (interp/typed.rs), counted up
// or down; the program goes on after it.
const up = { length: 2 ** 31 + 4 };
const down = { length: -(2 ** 31) - 4 };
let steps = 0;
function count(o: { length: number }): void {
  for (let i: i32 = 2147483640; i < o.length; i++) {
    steps++;
  }
}
function countDown(o: { length: number }): void {
  for (let i: i32 = -2147483640; i > o.length; i--) {
    steps++;
  }
}
for (const [what, f, o] of [["up", count, up], ["down", countDown, down]] as const) {
  steps = 0;
  try {
    f(o);
    print(what, "done", steps);
  } catch (e) {
    print(what, (e as Error).name, (e as Error).message, steps);
  }
}
// Within the range the same loop runs to its end.
steps = 0;
count({ length: 2147483647 });
print("within", steps);

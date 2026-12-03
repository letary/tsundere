// @error: is i32, but this value is dynamic: convert it with i32(x)
// A getter's result is dynamic, from a class or an object literal.
const o = {
  get n() {
    return 1;
  },
};
const k: i32 = o.n;

// @error: a private name can only be read as `o.#x` or tested with `#x in o`
// An early error: a private name alone, here the right side of `in` (`#x in #x in o` is
// `(#x in #x) in o`).
class A {
  #x = 1;
  m(o) {
    return #x in #x in o;
  }
}

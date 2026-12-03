// @error: `#x` is not declared in an enclosing class
// An early error: a class's heritage is outside its own private names.
class C extends ((o) => o.#x) {
  #x = 1;
}

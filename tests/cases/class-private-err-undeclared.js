// @error: `#y` is not declared in an enclosing class
// An early error: a private name no enclosing class declares, in code that never runs.
class A {
  #x = 1;
  m() {
    if (false) {
      return () => this.#y;
    }
    return this.#x;
  }
}

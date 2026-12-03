// @error: `#a` is declared twice in one class
// An early error: a getter and a setter make one private name only when both are static or
// neither is (and a field, a method or a second getter never pairs).
class A {
  get #a() {
    return 1;
  }
  static set #a(v) {}
}

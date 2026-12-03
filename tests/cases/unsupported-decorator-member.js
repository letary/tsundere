// @error: decorators are not supported yet
// Not supported yet: decorators on members.
function d(x) {
  return x;
}
class A {
  @d m() {}
}

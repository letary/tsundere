// @error: a private member cannot be deleted
// An early error: `delete` of a private member, also in parentheses or at the end of a chain.
class A {
  #x = 1;
  m() {
    return delete (this?.#x);
  }
}

// @error: Invalid access to super
// `super.x` in a plain function has no home object: an early error.
function f() {
  return super.x;
}

// @error: inside the scope of a `let` / `const` / `catch` binding
// A `var` inside the block of a `catch` binding of its name: JS (Annex B) lets it write the catch
// binding; it is rejected here.
function f() {
  try {
    throw 1;
  } catch (e) {
    var e = 2;
    return e;
  }
}
print(f());

// @error: `c` is a constant: it cannot be assigned
// Assigning a `const` is a compile error where the binding is known (JS raises a TypeError when
// the assignment runs: exc-const-assign.js). Here through a closure, by an update.
const c = 1;
function f() {
  c++;
}
f();
print(c);

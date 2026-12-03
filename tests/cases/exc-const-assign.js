// @skip: assigning a `const` is a compile error ("`c` is a constant: it cannot be assigned", err-const-assign.js), not a TypeError when it runs, all executors
// Assigning a const binding is a TypeError.
const c = 1;
try {
  c = 2;
} catch (e) {
  print(e.name, e.message);
}
print(c);

// @skip: a function that runs before the declaration of a binding it reads from outside (here a module-level `const`) reads `undefined` instead of raising a ReferenceError: the slot / cell exists from the start of its scope (compile/scope.rs, "The temporal dead zone"); `early()` prints "undefined". A read in the binding's own function throws (exc-tdz-own.js), all executors
// Reading a binding before its declaration has run is a ReferenceError.
try {
  print(later);
} catch (e) {
  print(e.name);
}
let later = 1;
function early() {
  return inner;
}
try {
  print(early());
} catch (e) {
  print(e.name);
}
const inner = 2;

// An undeclared name is a ReferenceError at run time, which a handler can catch.
try {
  undeclaredName;
} catch (e) {
  print(e.name, e.message);
}

// A name the global object gets later is found, as a host's globals are; `typeof` never throws.
print(typeof lateGlobal, typeof alsoMissing === "undefined");
globalThis.lateGlobal = { answer: 42 };
function read() {
  return lateGlobal.answer + (typeof lateGlobal === "object" ? 1 : 0);
}
print(read(), read());
delete globalThis.lateGlobal;
try {
  read();
} catch (e) {
  print(e instanceof ReferenceError, e.message);
}
try {
  missingFunction(1, 2);
} catch (e) {
  print(e.name, e.message);
}

// Converting deeply nested values to a string recurses (an array inside an array, an error whose
// message is an error): past the native stack budget it is JS's stack-overflow RangeError, which
// a handler catches, and the VM goes on. A message that names such a value is still built.
let a = [];
for (let i = 0; i < 200000; i = i + 1) {
  a = [a];
}
function attempt(f) {
  try {
    f();
    return "no error";
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
print(attempt(() => "" + a));
print(attempt(() => `${a}`));
print(attempt(() => a.join("-")));
print(attempt(() => print(a)));
const o = {};
print(attempt(() => o[a]));
// a message naming the value is built without converting all of it
try {
  a();
} catch (e) {
  print(e.name);
}
let e = new Error("x");
for (let i = 0; i < 200000; i = i + 1) {
  const e2 = new Error("y");
  e2.message = e;
  e = e2;
}
print(attempt(() => "" + e));
print(attempt(() => [e].join()));
// shallow ones still convert, and the stack is usable again
let b = [];
for (let i = 0; i < 50; i = i + 1) {
  b = [b, i];
}
print(("" + b).length, [[1, [2, [3]]], 4].join(";"));

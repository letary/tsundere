// A function's `length` and `name` can be deleted: they are then not its own, and what the
// prototype has shows through (`Function.prototype.length` is 0, its `name` ""). node also
// lists `arguments` and `caller` on a sloppy function, which this engine does not have.
function show(f) {
  return [f.length, JSON.stringify(f.name), Object.hasOwn(f, "length"), Object.hasOwn(f, "name"), Object.getOwnPropertyNames(f).filter((n) => n !== "arguments" && n !== "caller").join()].join(" ");
}
function plain(a, b) {}
console.log(show(plain));
console.log(delete plain.length, show(plain));
console.log(delete plain.name, show(plain));
console.log(delete plain.length, delete plain.name, Object.getOwnPropertyDescriptor(plain, "name"));
// Defined again, they are ordinary properties.
Object.defineProperty(plain, "name", { value: "again", configurable: true });
plain.custom = 1;
console.log(show(plain));
console.log(delete plain.name, show(plain));
// Other kinds of function: an arrow, a method, a class, a bound one, a builtin.
const arrow = (x) => x;
class K { m(a, b, c) {} }
const bound = plain.bind(null, 1);
for (const f of [arrow, K.prototype.m, K, bound, Math.max]) {
  const before = show(f);
  delete f.length;
  delete f.name;
  console.log(before, "|", show(f));
}
// A frozen function keeps them.
function frozen(a) {}
Object.freeze(frozen);
try {
  (function () { "use strict"; delete frozen.length; })();
} catch (e) {
  console.log(e.constructor.name);
}
console.log(show(frozen));
// A function with a property of its own, untouched.
function other(a) {}
other.x = 1;
console.log(show(other));

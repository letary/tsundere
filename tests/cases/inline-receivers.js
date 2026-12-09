// @env: TSUN_INLINE_OWN=1
// Receivers of inlined bodies that are no instance (docs/language.md, "Inlined calls"): null and
// undefined raise the read's TypeError before the guard, with its message; a primitive whose
// prototype has the method gets it as `this` as it is (strict code), the guard passing for the
// method's own function; a getter put on String.prototype runs for a string through the read as
// written (the guard tests ordinary objects only). A function, an array and a typed array as
// receivers of a getter defined on them.
class P {
  constructor(n) {
    this.n = n;
  }
  plusOne() {
    return typeof this === "object" ? this.n + 1 : "prim:" + typeof this + ":" + this;
  }
  get kind() {
    return typeof this + "/" + (this === null || this === undefined ? "none" : this.length);
  }
}

// (A "not a function" message names the value here, the expression in V8: only its kind.)
const what = (e) => e.constructor.name + (e.message.includes("not a function") ? "" : ": " + e.message);
function call(x) {
  try {
    return x.plusOne();
  } catch (e) {
    return what(e);
  }
}
function read(x) {
  try {
    return x.kind;
  } catch (e) {
    return what(e);
  }
}

print(call(new P(1)), call(null), call(undefined), call(5), call("s"));
Number.prototype.plusOne = P.prototype.plusOne;
String.prototype.plusOne = P.prototype.plusOne;
print(call(5), call("s"), call(true), call(2.5));

const kind = Object.getOwnPropertyDescriptor(P.prototype, "kind");
print(read(new P(2)), read(null), read(undefined), read("abc"));
Object.defineProperty(String.prototype, "kind", kind);
Object.defineProperty(Array.prototype, "kind", kind);
Object.defineProperty(Function.prototype, "kind", kind);
Object.defineProperty(Object.getPrototypeOf(Uint8Array.prototype), "kind", kind);
print(read("abc"), read([1, 2]), read(function (a, b) {}), read(new Uint8Array(4)), read({ length: 9, __proto__: P.prototype }));

// Arguments are evaluated once, in order, before the guard; a receiver that raises in an argument.
const log = [];
const p = new P(10);
const r = p.plusOne((log.push("a1"), 1), (log.push("a2"), 2));
print(r, log.join(","));
function boom() {
  throw new Error("in an argument");
}
try {
  p.plusOne(boom());
} catch (e) {
  print(e.message);
}

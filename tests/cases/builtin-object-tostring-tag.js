// Object.prototype.toString uses [Symbol.toStringTag] when it is a string: Math, JSON, console,
// Symbol.prototype and the iterators name themselves through it, and so can a program's object
// or class (a getter included). A tag that is no string is ignored; the realm's are read-only.
const tag = (v) => Object.prototype.toString.call(v);
print("" + Math, "" + JSON, `${console}`);
Math.tag = Object.prototype.toString;
JSON.tag = Object.prototype.toString;
print(Math.tag(), JSON.tag(), tag(console), tag(Symbol("s")), tag(Symbol.prototype), Math[Symbol.toStringTag], JSON[Symbol.toStringTag]);
print(tag([].values()), tag(""[Symbol.iterator]()), tag(Object.getPrototypeOf(Object.getPrototypeOf([].keys()))));
// The builtin tags without a symbol.
print(tag(undefined), tag(null), tag([]), tag(() => 1), tag(new Error("e")), tag("s"), tag(1), tag(true), tag({}), tag(Object.prototype));
print(tag(Array.prototype), tag(String.prototype), tag(Number.prototype), tag(Error.prototype), tag(TypeError.prototype));
// A program's tag.
const own = { [Symbol.toStringTag]: "Custom" };
class Tagged {
  get [Symbol.toStringTag]() {
    return "Tagged:" + this.n;
  }
  constructor(n) {
    this.n = n;
  }
}
class Sub extends Tagged {}
print(tag(own), String(own), `${new Tagged(1)}`, tag(new Sub(2)), tag(Tagged));
// What is no string is ignored; a function can carry a tag too.
print(tag({ [Symbol.toStringTag]: 5 }), tag({ [Symbol.toStringTag]: { toString: () => "no" } }), tag({ [Symbol.toStringTag]: "" }));
const fn = function () {};
fn[Symbol.toStringTag] = "Fn";
print(tag(fn), Object.getOwnPropertySymbols(fn).length);
// Array.prototype.toString falls back on it when `join` is not callable.
print(Array.prototype.toString.call({ join: 1, [Symbol.toStringTag]: "Joinless" }), Array.prototype.toString.call({}));
// The realm's tags are read-only, also through an object that inherits one.
const results = [];
for (const f of [() => (Math[Symbol.toStringTag] = "M"), () => ([].values()[Symbol.toStringTag] = "I"), () => (Symbol.prototype[Symbol.toStringTag] = "S")]) {
  try {
    f();
    results.push("assigned");
  } catch (e) {
    results.push(e.name);
  }
}
print(results.join(), Math[Symbol.toStringTag], tag([].values()));

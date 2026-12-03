// Object(), Object.getPrototypeOf, Object.hasOwn, Object.is, and Object.prototype's
// hasOwnProperty, toString and valueOf. The prototype methods are called as properties of the
// object they are about (a plain object does not inherit them yet: builtin-object-inherit.js).
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return show(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
// Object()
const o = { k: 1 };
print(Object(o) === o, new Object(o) === o, show(Object()), show(new Object()), show(Object(null)), show(Object(undefined)), typeof Object());
const arr = [1];
print(Object(arr) === arr, Object(Math) === Math, Object.length, Object.name, typeof Object.prototype);
// getPrototypeOf
const P = Object.prototype;
print(Object.getPrototypeOf({}) === P, Object.getPrototypeOf(o) === P, Object.getPrototypeOf(Object()) === P, Object.getPrototypeOf(P));
print(Object.getPrototypeOf([]) === Array.prototype, Object.getPrototypeOf(Array.prototype) === P, Object.getPrototypeOf(Math) === P, Object.getPrototypeOf(JSON) === P);
print(Object.getPrototypeOf("s") === Object.getPrototypeOf("t"), Object.getPrototypeOf(Object.getPrototypeOf("s")) === P);
print(Object.getPrototypeOf(new TypeError("x")) === TypeError.prototype, Object.getPrototypeOf(TypeError.prototype) === Error.prototype, Object.getPrototypeOf(Error.prototype) === P);
print(Object.getPrototypeOf(JSON.parse("{}")) === P, Object.getPrototypeOf(Object.fromEntries([])) === P);
let depth = 0;
for (let p = new RangeError("r"); p !== null; p = Object.getPrototypeOf(p)) depth++;
print(depth);
print(check(() => Object.getPrototypeOf(null)), check(() => Object.getPrototypeOf()));
// hasOwn and hasOwnProperty
const h = { a: 1, 1: "one", u: undefined, hasOwnProperty: Object.prototype.hasOwnProperty };
print(Object.hasOwn(h, "a"), Object.hasOwn(h, "b"), Object.hasOwn(h, 1), Object.hasOwn(h, "1"), Object.hasOwn(h, "u"), Object.hasOwn(h, "toString"));
print(h.hasOwnProperty("a"), h.hasOwnProperty("zz"), h.hasOwnProperty(1), h.hasOwnProperty("hasOwnProperty"), h.hasOwnProperty());
print(Object.hasOwn([5, 6], 0), Object.hasOwn([5, 6], "1"), Object.hasOwn([5, 6], 2), Object.hasOwn([5], "length"), Object.hasOwn([5], "push"), Object.hasOwn([], "-0"));
print(Object.hasOwn("ab", 1), Object.hasOwn("ab", 2), Object.hasOwn("ab", "length"), Object.hasOwn("ab", "slice"), Object.hasOwn(5, "x"), Object.hasOwn(true, "valueOf"));
print(Object.hasOwn(Math.max, "length"), Object.hasOwn(Math.max, "name"), Object.hasOwn(Math.max, "prototype"), Object.hasOwn(Array, "isArray"), Object.hasOwn(Array, "prototype"), Object.hasOwn(Array, "map"));
print(Object.hasOwn(() => 1, "prototype"), Object.hasOwn(() => 1, "length"), Object.hasOwn(Math, "abs"), Object.hasOwn(Array.prototype, "map"), Object.hasOwn(new Error("x"), "message"), Object.hasOwn(new Error(), "message"));
print(Object.hasOwn({ 1.5: 1 }, 1.5), Object.hasOwn({ "-0": 1 }, -0), Object.hasOwn({ 0: 1 }, -0), Object.hasOwn({ null: 1 }, null), Object.hasOwn({ undefined: 1 }));
print(check(() => Object.hasOwn(null, "a")), check(() => Object.hasOwn(undefined)));
const hop = Object.prototype.hasOwnProperty;
print(check(() => hop("a")));
// is: SameValue
const nan = 0 / 0;
print(Object.is(nan, nan), Object.is(0, -0), Object.is(-0, -0), Object.is(0, 0), Object.is("a", "a"), Object.is({}, {}), Object.is(o, o), Object.is(), Object.is(null, undefined), Object.is(1, "1"));
// toString
const t = { tag: Object.prototype.toString };
print(t.tag(), Object.prototype.toString(), [1].concat !== undefined);
const ts = Object.prototype.toString;
print(ts());
const tagged = [
  { v: [], tag: ts },
  { v: () => 1, tag: ts },
];
const e = new Error("x");
e.tag = ts;
print(e.tag(), JSON.stringify(tagged.length));
const holder = { list: [1, 2], tag: ts };
print(holder.tag(), Object.prototype.toString.length, Object.prototype.toString.name);
// valueOf: the object itself
const v = { valueOf: Object.prototype.valueOf, n: 1 };
print(v.valueOf() === v, Object.prototype.valueOf.length, Object.prototype.hasOwnProperty.length);
const valueOf = Object.prototype.valueOf;
print(check(() => valueOf()));
print(Object.getPrototypeOf.length, Object.hasOwn.length, Object.is.length, Object.is.name, Object.hasOwn.name);

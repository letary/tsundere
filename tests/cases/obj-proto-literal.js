// `__proto__: v` in an object literal sets the prototype (an object or null; anything else is
// ignored) and makes no property. A computed `["__proto__"]`, a shorthand and a method of that
// name are ordinary properties.
const base = {
  greet() {
    return "hi from base";
  },
};
const o = { a: 1, __proto__: base, b: 2 };
print(Object.getPrototypeOf(o) === base, o.greet(), Object.keys(o).join(","), Object.hasOwn(o, "__proto__"));

const none = { __proto__: null, x: 1 };
print(Object.getPrototypeOf(none), none.x, "toString" in none);

for (const v of [5, "s", undefined, true]) {
  const p = { __proto__: v };
  print(typeof v, Object.getPrototypeOf(p) === Object.prototype);
}

const quoted = { "__proto__": base };
print(Object.getPrototypeOf(quoted) === base);

const computed = { ["__proto__"]: 1 };
print(Object.keys(computed).join(), computed.__proto__, Object.getPrototypeOf(computed) === Object.prototype);

const __proto__ = 9;
const short = { __proto__ };
print(Object.keys(short).join(), Object.getOwnPropertyDescriptor(short, "__proto__").value);

const method = {
  __proto__() {
    return "method";
  },
};
print(Object.keys(method).join(), method.__proto__());

// The value is not named after the key.
const fn = { __proto__: function () {} };
print(JSON.stringify(Object.getPrototypeOf(fn).name));

// A computed key and the prototype together; a function's prototype chain.
const both = { ["__proto__"]: "own", __proto__: base };
print(Object.keys(both).join(), Object.getPrototypeOf(both) === base);
function Ctor() {}
const inst = { __proto__: Ctor.prototype };
print(inst instanceof Ctor);

// In a pattern `__proto__` is a property name like any other, and may repeat.
const { __proto__: p1, __proto__: p2 } = { ["__proto__"]: base };
print(p1 === base, p2 === base);

// Object.keys, values, entries: the own enumerable string-keyed properties after ToObject, in JS's
// order (array indices ascending, then the other names in the order they were added). An array's
// and a string's are their indices; a function, a number and a boolean have none; a builtin's
// methods and an error's message are not enumerable.
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return show(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const o = { b: 1, 2: "two", a: 2, 1: "one", "-1": 3, "01": 4, 4294967294: 5, 4294967295: 6, 1.5: 7, "": 8 };
print(show(Object.keys(o)));
print(show(Object.values(o)));
print(show(Object.entries(o)));
const later = { z: 1 };
later.y = 2;
later[10] = 3;
later[9] = 4;
later.x = 5;
later.z = 6;
print(show(Object.keys(later)), show(Object.values(later)));
print(show(Object.keys({})), show(Object.values({})), show(Object.entries({})));
// arrays and strings: their indices; length is not enumerable
print(show(Object.keys([4, 5, 6])), show(Object.values([4, [5]])), show(Object.entries(["x"])), show(Object.keys([])));
print(show(Object.keys("hi")), show(Object.values("hé")), show(Object.entries("😀")), show(Object.keys("")));
// other primitives have no own enumerable properties
print(show(Object.keys(5)), show(Object.values(true)), show(Object.entries(-0)), show(Object.keys(0 / 0)));
// functions, builtins, errors
print(show(Object.keys(() => 1)), show(Object.keys(function f(a, b) {})), show(Object.keys(Math.max)), show(Object.keys(Array)), show(Object.keys(Object)));
print(show(Object.keys(Math)), show(Object.keys(JSON)), show(Object.keys(Array.prototype)), show(Object.keys(Object.prototype)), show(Object.keys(Error.prototype)));
print(show(Object.keys(new Error("x"))), show(Object.keys(new TypeError())), show(Object.values(new RangeError("r"))));
const e = new Error("m");
e.code = 42;
print(show(Object.keys(e)), show(Object.entries(e)), e.message);
const caught = (() => {
  try {
    null.x;
  } catch (err) {
    return err;
  }
})();
print(show(Object.keys(caught)), caught instanceof TypeError);
// a property added to a builtin is enumerable
Math.extra = 1;
print(show(Object.keys(Math)), Math.extra);
// values reads each property when it gets to it
const nested = { a: [1], b: { c: 2 } };
const vals = Object.values(nested);
print(vals[0] === nested.a, vals[1] === nested.b, show(Object.entries(nested)));
// undefined and null are TypeErrors
print(check(() => Object.keys(null)), check(() => Object.values()), check(() => Object.entries(undefined)));
print(Object.keys.length, Object.values.length, Object.entries.length, Object.keys.name, Object.entries.name);

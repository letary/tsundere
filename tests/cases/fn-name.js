// A function's `name`: a declaration's or a named expression's name, a builtin's name, "" for an
// anonymous function passed on directly. (One defined into a binding or a property takes its
// name: fn-props.js.)
function foo(a, b) {
  return a;
}
const named = function inner() {};
print(foo.name, foo.length, named.name, typeof foo.name);
print(Math.max.name, Math.max.length, now.name, Error.name, TypeError.name, [].map.name, "".slice.name);
print((function () {}).name === "", (() => 1).name === "", [1].map.name.length);
const names = [Math.floor, [].push, "".indexOf].map((f) => f.name);
print(names.join(","));
// ToString of an error prototype is Error.prototype.toString on itself
print("" + Error.prototype, "" + TypeError.prototype, `${RangeError.prototype}`, [SyntaxError.prototype].join());

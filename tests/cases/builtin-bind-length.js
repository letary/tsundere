// A bound function's length: the target's own length when it is a number, less the bound
// arguments, at least 0; +Infinity stays, an inherited length counts as none.
function f(a, b, c) {}
const len = (target, ...args) => target.bind(null, ...args).length;
console.log(len(f), len(f, 1), len(f, 1, 2, 3, 4), len(Math.max), len(len));
for (const l of [Infinity, -Infinity, 2 ** 53, 2 ** 32 + 1, -5, 2.9, NaN, "3", -0]) {
  const g = function () {};
  Object.defineProperty(g, "length", { value: l });
  console.log(String(l), Object.is(g.bind().length, -0) ? "-0" : g.bind().length, g.bind(null, 1).length);
}
const h = function (x) {};
delete h.length;
Object.prototype.length = 41;
console.log(h.bind().length, h.hasOwnProperty("length"));
delete Object.prototype.length;
const d = Object.getOwnPropertyDescriptor(f.bind(), "length");
console.log(d.value, d.writable, d.enumerable, d.configurable);

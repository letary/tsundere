// Reading a property an object does not have gives undefined: plain objects, arrays, functions,
// at fresh and at cached sites, then the property appears.
const o = { a: 1 };
print(o.b, o.b === undefined, o.push, o.length, o.sqrt);
const arr = [1, 2];
print(arr.foo, arr.x === undefined, arr.length);
function fn() { return 1; }
print(fn.x, fn.y === undefined, Math.sqrt === undefined);
function readB(x) { return x.b; }
let s = 0;
for (let i = 0; i < 5; i++) {
  if (readB(o) === undefined) s++;
  if (i === 2) o.b = 7;
}
print(s, readB(o));
// a missing nested object is undefined; reading through it would be an error, so test first
const nested = { inner: { v: 3 } };
print(nested.inner.v, nested.other, nested.other === undefined ? -1 : 1);
// string-literal keys reach the same properties
const q = { "a b": 1, c: 2 };
print(q["a b"], q["c"], q.c, q["missing"]);
q["d e"] = 5;
print(q["d e"]);

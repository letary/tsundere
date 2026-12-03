// for..in: the own keys in JS's order (integer keys ascending, then the others in insertion
// order), keys as strings, arrays and strings by index, nothing for undefined / null / numbers /
// functions, keys added during the loop not visited, a binding per iteration, break / continue,
// an existing variable and a var as the head, and an array that shrinks while it is walked (a
// key it no longer has is skipped).
const o = { b: 1, 2: "two", a: 2, 1: "one", z: 3, 10: "ten" };
let keys = "";
for (const k in o) keys += k + "=" + o[k] + " ";
print(keys.slice(0, keys.length - 1));
for (const k in { x: 1 }) print(typeof k);
let s = "";
for (const i in [5, 6, 7]) s += i + typeof i + " ";
print(s.slice(0, s.length - 1));
s = "";
for (const i in "abc") s += i;
print(s);
for (const k of [undefined, null, 42, true]) {
  for (const x in k) print("never", x);
}
function fn() {}
for (const k in fn) print("never", k);
// Keys added during the loop are not visited.
const grow = { a: 1 };
s = "";
for (const k in grow) {
  s += k;
  grow["n" + k] = 1;
}
print(s);
// A binding per iteration.
const fs = [];
for (const k in { p: 1, q: 2 }) fs.push(() => k);
print(fs.map((f) => f()).join());
// break, continue.
s = "";
for (const k in { a: 1, b: 2, c: 3, d: 4 }) {
  if (k === "b") continue;
  if (k === "d") break;
  s += k;
}
print(s);
// Other heads.
let last;
for (last in { u: 1, v: 2 }) {
}
print(last);
function withVar() {
  for (var w in [1, 2, 3]) {
  }
  return w;
}
print(withVar());
// An array that shrinks: the keys it no longer has are skipped.
const arr = [1, 2, 3, 4];
s = "";
for (const i in arr) {
  s += i;
  arr.pop();
}
print(s);
// An empty object, a nested object's keys only.
for (const k in {}) print("never", k);
s = "";
for (const k in { outer: { inner: 1 } }) s += k;
print(s);

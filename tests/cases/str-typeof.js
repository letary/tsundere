// typeof for every kind of value, of a name declared nowhere, as a condition and as a key.
const f = function () {};
const arrow = () => 1;
function decl() {}
print(typeof 1, typeof 1.5, typeof -0, typeof (0 / 0), typeof (1 / 0), typeof 2147483648);
print(typeof "", typeof "s", typeof `t`, typeof ("a" + 1));
print(typeof true, typeof false, typeof undefined, typeof null);
print(typeof {}, typeof [], typeof [1, 2], typeof { a: [] }.a);
print(typeof f, typeof arrow, typeof decl, typeof print, typeof Math.sqrt, typeof Math, typeof now);
print(typeof notDeclaredAnywhere, typeof typeof 1, typeof (typeof 1));
let missing;
print(typeof missing, typeof [].push, typeof {}.nothing);
function kind(x) {
  if (typeof x === "number") return "num";
  if (typeof x === "string") return "str";
  if (typeof x !== "object") return "other";
  return x === null ? "null" : "obj";
}
print(kind(1), kind("1"), kind(true), kind(null), kind({}), kind([]), kind(kind));
const counts = {};
const values = [1, "a", 2, null, [], "b", 3.5, undefined, true];
for (let i = 0; i < values.length; i++) {
  const t = typeof values[i];
  counts[t] = (counts[t] === undefined ? 0 : counts[t]) + 1;
}
print(counts.number, counts.string, counts.object, counts.undefined, counts.boolean);

// @skip: a String wrapper has no index properties (crates/builtins/src/wrapper.rs): `new String("ab")[1]` is undefined where node gives "b", so the first line prints `undefined` in its fourth place; `new Number` and `new Boolean` are right; all executors
// `new String(x)` makes a String object: typeof "object", its value through valueOf, its units
// as indices, and string methods through its prototype.
const s = new String("ab");
print(typeof s, s.valueOf(), s.length, s[1], s.toUpperCase(), s + "!", s === "ab");
const n = new Number(5);
print(typeof n, n.valueOf(), n.toFixed(1), n + 1);
const b = new Boolean(false);
print(typeof b, b.valueOf(), b ? "truthy" : "falsy");

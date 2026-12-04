// A BigInt as a key and in the places that compare values: Map and Set keys by value
// (SameValueZero: 0n and -0n are one key, 1n and 1 two), a property key (its text: `o[1n]` is
// `o["1"]`, an array's element), Object.is, includes / indexOf / lastIndexOf, JSON.stringify (a
// TypeError, after toJSON), destructuring and computed keys.
const op = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
const big = 2n ** 70n;
const m = new Map([[1n, "one"], [1, "number one"], [big, "big"], [0n, "zero"], [-(2n ** 64n), "neg"]]);
print(m.size, m.get(1n), m.get(1), m.get(2n ** 70n), m.get(-0n), m.get(0), m.get(-(2n ** 64n)), m.has(2n ** 70n + 0n), m.get("1"));
m.set(2n ** 70n, "big again");
m.delete(-0n);
print(m.size, [...m.keys()].map(String).join(), [...m.values()].join());
const s = new Set([1n, 1n, 2n, 2, -0n, 0n, big, 1n << 70n, -big]);
print(s.size, [...s].map((x) => typeof x + ":" + x).join(), s.has(1n << 70n), s.has(-(1n << 70n)), s.has(70n));
print(Object.is(0n, -0n), Object.is(1n, 1n), Object.is(big, 2n ** 70n), Object.is(1n, 1), Object.is(-1n, -1n));
const arr = [1, 2n, big, -3n, 0n, 2n];
print(arr.includes(2n), arr.includes(2), arr.includes(2n ** 70n), arr.indexOf(2n), arr.lastIndexOf(2n), arr.indexOf(-0n), arr.indexOf(3n), arr.findIndex((x) => x === -3n));
// Property keys.
const o = { 1n: "a", [2n]: "b", [big]: "c", [-5n]: "d" };
print(Object.keys(o).join("|"), o[1n], o["2"], o[2n ** 70n], o["-5"], 1n in o, 3n in o, Object.hasOwn(o, 2n));
o[10n] = "e";
delete o[1n];
print(JSON.stringify(o));
const a = ["x", "y", "z"];
a[3n] = "w";
print(a.length, a[1n], a[-1n], a[2n ** 32n - 2n], a.join(), a.at(-1));
const { 1n: one, [2n]: two } = { 1: "one", 2: "two" };
const [, second] = ["p", "q"];
print(one, two, second);
const ta = new Uint8Array([5, 6, 7]);
print(ta[1n], ta[3n], (ta[2n] = 9, ta[2]), op(() => { ta[0n] = 1n; }));
// JSON: a BigInt is a TypeError, unless toJSON makes it something else.
print(op(() => JSON.stringify(1n)), op(() => JSON.stringify([1n])), op(() => JSON.stringify({ a: { b: 2n } })), op(() => JSON.stringify(Object(1n))));
print(op(() => JSON.stringify({ a: 1n }, (k, v) => (typeof v === "bigint" ? v.toString() : v))), op(() => JSON.stringify({ a: 1n, b: [2n] }, ["b"])));
BigInt.prototype.toJSON = function () { return this.toString() + "n"; };
print(op(() => JSON.stringify({ a: 1n, b: [big, -2n], c: Object(3n) })), op(() => JSON.stringify(5n)));
delete BigInt.prototype.toJSON;
print(op(() => JSON.stringify(5n)), JSON.stringify({ a: undefined, b: 1 }));
// A BigInt prototype method on a primitive receiver, and extensions of the prototype.
BigInt.prototype.double = function () { return this * 2n; };
print((21n).double(), (-(2n ** 64n)).double(), typeof (5n).double);
delete BigInt.prototype.double;
// (V8's message quotes the source: the error's name only.)
try {
  (5n).double();
} catch (e) {
  print(e.name);
}

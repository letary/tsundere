// A BigInt against everything else: the TypeError of mixing it with a number in arithmetic (and of
// unary `+` and `>>>`), the comparisons and `==` with numbers by mathematical value (NaN,
// infinities, -0, 2^53 +- 1, fractions), with strings through StringToBigInt, with booleans, null,
// undefined, symbols and objects (ToPrimitive), and `===` (false with any number). typeof,
// truthiness, and what ToNumber and ToString do with one.
const op = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
// Only the error's name, where the message names source text V8 quotes and the engine does not.
const nm = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name;
  }
};
const P = (k) => 1n << BigInt(k);
const bigs = [0n, 1n, -1n, 2n, P(53) - 1n, P(53), P(53) + 1n, -(P(53) + 1n), P(64), P(1024), -P(1100)];
const others = [0, -0, 1, -1, 1.5, -1.5, 2, 2 ** 53 - 1, 2 ** 53, 2 ** 53 + 2, -(2 ** 53) - 2, 2 ** 64, 1.7976931348623157e308, -1.7976931348623157e308, NaN, Infinity, -Infinity,
  "1", " 1 ", "1.0", "0x10", "-1", "", "abc", "9007199254740993", true, false, null, undefined,
  { valueOf: () => 1n }, { valueOf: () => 2 }, { toString: () => "1" }, [1], [], new Date(0)];
const name = (x) => (typeof x === "string" ? JSON.stringify(x) : typeof x === "object" && x !== null ? "obj:" + String(x.valueOf?.() ?? x) : String(x));
for (const a of bigs) {
  for (const b of others) {
    print(String(a).slice(0, 24), name(b), a == b, a != b, a === b, a < b, a <= b, a > b, a >= b, b < a, b == a);
  }
}
// Mixing in arithmetic: a TypeError for every operator, after both operands are converted.
let order = [];
const tracked = (v, tag) => ({ valueOf() { order.push(tag); return v; } });
for (const [x, y] of [[1n, 1], [1, 1n], [1n, "1"], ["1", 1n], [1n, true], [1n, null], [1n, undefined], [tracked(1n, "a"), tracked(1, "b")], [tracked(1, "c"), tracked(1n, "d")]]) {
  print(op(() => x + y), op(() => x - y), op(() => x * y), op(() => x / y), op(() => x % y), op(() => x ** y), op(() => x & y), op(() => x | y), op(() => x ^ y), op(() => x << y), op(() => x >> y), op(() => x >>> y));
}
print(order.join(""));
print(op(() => +1n), op(() => 1n >>> 0n), op(() => -1n >>> 1n), op(() => Symbol() + 1n), op(() => 1n + Symbol()), op(() => 1n < Symbol()), op(() => Symbol() == 1n));
print(op(() => 1n + "2"), op(() => "2" + 1n), op(() => `${1n}${-2n}`), op(() => 1n + [3]), op(() => 1n + {}), op(() => [1n, 2n] + ""), op(() => String([1n, [2n, -3n]])));
// What else converts.
print(op(() => Math.max(1n, 2)), op(() => isNaN(1n)), op(() => isFinite(1n)), op(() => Number(1n)), op(() => [1, 2].at(1n)), op(() => "abc".charAt(1n)), op(() => new Array(2n)));
print(op(() => new Uint8Array([1n])), op(() => new Float64Array(1).fill(1n)), op(() => { const t = new Int32Array(2); t[0] = 5n; return t[0]; }), op(() => Math.abs(-5n)));
print(op(() => (5n).foo), op(() => { "use strict"; const x = 5n; x.foo = 1; }), nm(() => "foo" in 5n), op(() => 5n instanceof BigInt), op(() => Object(5n) instanceof BigInt));
print(nm(() => 1n()), nm(() => new (5n)()), nm(() => [...5n]), nm(() => { for (const x of 7n); }), op(() => Object.keys(5n)), op(() => Object.getPrototypeOf(5n) === BigInt.prototype));
// typeof, truthiness.
for (const v of [0n, -0n, 1n, -1n, P(64), Object(0n)]) print(typeof v, !!v, v ? "t" : "f", v || "or", v && "and", v ?? "nn", Boolean(v));
print(typeof BigInt, typeof BigInt.prototype, typeof Object(1n), typeof Object(1n).valueOf(), typeof BigInt(1), BigInt.length, BigInt.name, BigInt.prototype.constructor === BigInt);
print(op(() => new BigInt(1)), op(() => BigInt.prototype.valueOf.call(1)), op(() => BigInt.prototype.toString.call("1")), op(() => BigInt.prototype.toString.call(Object(-9n), 3)));
print(Object.prototype.toString.call(1n), Object.prototype.toString.call(Object(1n)), String(Object(-5n)), Object(7n) + 1n, Object(7n) == 7n, Object(7n) === Object(7n), JSON.stringify(Object(3n) + ""));
// switch compares strictly.
for (const v of [1n, 1, "1", 2n]) {
  switch (v) {
    case 1n: print("1n", typeof v); break;
    case 1: print("1", typeof v); break;
    default: print("default", typeof v);
  }
}

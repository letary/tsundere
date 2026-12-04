// BigInt64Array and BigUint64Array: every form of construction, the conversions of a store
// (ToBigInt: a number is a TypeError, a string parses, a boolean converts, an object through
// valueOf), the wrap at 2^63 and 2^64 in both types and signs, the content-type TypeErrors (a
// BigInt array and a number array never take each other's elements), a buffer shared with the
// other kinds, and the prototype's methods on them.
const t = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
const show = (a) => a.constructor.name + "[" + Array.prototype.join.call(a, ",") + "]";

// Construction.
function* gen() {
  yield 1n;
  yield -2n;
  yield 3n;
}
const buf = new ArrayBuffer(32);
for (const T of [BigInt64Array, BigUint64Array]) {
  print(T.name, T.length, T.BYTES_PER_ELEMENT, T.prototype.BYTES_PER_ELEMENT, Object.getPrototypeOf(T) === Object.getPrototypeOf(Int8Array));
  print(show(new T()), show(new T(3)), show(new T([5n, -1n])), show(new T(gen())), show(new T({ length: 3, 0: 7n, 1: true, 2: "9" })), t(() => new T({ length: 2, 0: 1n })));
  print(show(new T(new BigInt64Array([-1n, 2n]))), show(new T(new BigUint64Array([2n ** 64n - 1n, 4n]))));
  const v = new T(buf, 8, 2);
  print(v.length, v.byteOffset, v.byteLength, v.buffer === buf, show(new T(buf)), show(new T(buf, 16)));
  print(t(() => T(1)), t(() => new T(5n)), t(() => new T([1, 2])), t(() => new T(["1", 2])));
  print(t(() => new T(buf, 4)), t(() => new T(new ArrayBuffer(12))), t(() => new T(buf, 40)), t(() => new T(buf, 8, 4)));
  print(t(() => new T(new Int8Array(2))), t(() => new T(new Float64Array(2))), t(() => new T({ [Symbol.iterator]: 3 })));
  print(show(T.of(1n, -1n, "7", true)), t(() => T.of(1n, 2)), show(T.from([1n, 2n])), show(T.from(gen(), (x, i) => x * BigInt(i + 10))));
  print(show(T.from({ length: 2, 0: 3n, 1: false })), t(() => T.from([1n, 1.5])), t(() => T.from(new Float32Array(1))), show(T.from(new BigInt64Array([8n]))));
}

// Element stores: ToBigInt, then the low 64 bits.
const wrap = [0n, 1n, -1n, 2n ** 63n - 1n, 2n ** 63n, -(2n ** 63n), -(2n ** 63n) - 1n, 2n ** 64n - 1n, 2n ** 64n, 2n ** 64n + 5n, -(2n ** 64n), 2n ** 200n + 3n, -(2n ** 130n) - 7n];
const s = new BigInt64Array(wrap.length);
const u = new BigUint64Array(wrap.length);
wrap.forEach((x, i) => {
  s[i] = x;
  u[i] = x;
});
print(s.join(" "));
print(u.join(" "));
print(wrap.every((x, i) => s[i] === BigInt.asIntN(64, x) && u[i] === BigInt.asUintN(64, x)));
const e = new BigInt64Array(2);
for (const v of ["12", " 0x10 ", "-3", "", true, false, Object(5n), { valueOf: () => -6n }, { toString: () => "77" }]) {
  e[0] = v;
  print(typeof e[0], e[0]);
}
for (const v of [1, 1.5, NaN, undefined, null, Symbol("s"), "1.5", "x", {}, [1n]]) print(t(() => (e[1] = v)));
e[5] = 9n;
e[-1] = 9n;
e["1.5"] = 9n;
print(e[5], e[-1], e["1.5"], 5 in e, Object.keys(e).join(), t(() => (e[7] = 1)), t(() => (e[-1] = "z")));
print(typeof s[0], s[0] === 0n, s[1] + 1n, t(() => s[1] + 1), t(() => +s[1]), Number(s[1]), String(u[2]), u[2] > s[2], s[2] == -1);

// A buffer shared with the other kinds: the bytes agree.
const shared = new ArrayBuffer(16);
const b64 = new BigInt64Array(shared);
const fl64 = new Float64Array(shared);
const u8 = new Uint8Array(shared);
const u64 = new BigUint64Array(shared, 8, 1);
fl64[0] = 1.5;
b64[1] = -2n;
print(b64[0], b64[0].toString(16), u8.join(","), u64[0], fl64[1]);
u8[15] = 0x7f;
print(b64[1], u64[0], new DataView(shared).getBigInt64(8, true), b64.subarray(1)[0] === b64[1], b64.subarray(1).byteOffset);
const own = new BigUint64Array([1n, 2n ** 64n - 2n]);
const viewOfOwn = new Uint32Array(own.buffer);
print(viewOfOwn.join(","), own.buffer === own.buffer, new BigInt64Array(own.buffer).join());

// The content type: set, the species' arrays.
const big = new BigInt64Array([4n, 5n, 6n]);
print(t(() => big.set(new Int8Array(1))), t(() => new Int8Array(3).set(big)), t(() => big.set([1])), t(() => big.set([1n], 3)));
big.set(new BigUint64Array([2n ** 64n - 1n]), 2);
big.set([7n, "8"]);
print(show(big));
big.set(big.subarray(0, 2), 1);
print(show(big));
const other = (C) => {
  const a = new BigInt64Array([1n, 2n]);
  a.constructor = { [Symbol.species]: C };
  return a;
};
// (V8 checks the content type of the species' array in `slice` only; the others are test262's.)
print(t(() => show(other(Float64Array).slice(0))), t(() => show(other(Int16Array).slice(1))));
print(t(() => show(other(BigUint64Array).slice(0))), t(() => show(other(BigUint64Array).map((x) => -x))), t(() => show(other(BigUint64Array).subarray(1))));
const num = new Float32Array([1, 2]);
num.constructor = { [Symbol.species]: BigInt64Array };
print(t(() => num.slice(0)));

// The prototype's methods.
const a = new BigInt64Array([3n, -1n, 2n, -1n, 10n]);
const ua = new BigUint64Array([3n, 2n ** 64n - 1n, 2n]);
print(show(a.fill(4n, 3)), t(() => a.fill(1)), show(new BigUint64Array(3).fill(-1n)), show(new BigInt64Array(3).fill("5", 1)));
print(a.includes(4n), a.includes(4), a.indexOf(-1n), a.lastIndexOf(4n), a.indexOf(-1), a.at(-1), a.join(" | "), a.toString(), ua.toString());
print(show(a.slice(1, 3)), show(a.subarray(-2)), show(a.map((x) => x * x)), show(a.filter((x) => x > 0n)), t(() => a.map((x) => 1)));
print(a.every((x) => typeof x === "bigint"), a.some((x) => x < 0n), a.find((x) => x > 3n), a.findIndex((x) => x === 2n), a.findLast((x) => x < 0n), a.findLastIndex((x) => x > 100n));
print(a.reduce((x, y) => x + y), a.reduceRight((x, y) => x - y), a.reduce((x, y) => x + y, 100n));
let each = [];
a.forEach((x, i, arr) => each.push(i + ":" + x + ":" + (arr === a)));
print(each.join(" "));
print([...a.keys()].join(), [...a.values()].join(), [...a.entries()].join(" "), [...a].join(), Array.from(ua).join());
print(show(a.toReversed()), show(a.with(0, -5n)), show(a.with(-1, "6")), t(() => a.with(0, 1)), t(() => a.with(9, 1n)));
print(show(a.reverse()), show(a.copyWithin(0, 3)), show(new BigUint64Array([1n, 2n, 3n, 4n]).copyWithin(1, 0, 2)));
print(Object.prototype.toString.call(a), a[Symbol.toStringTag], ua[Symbol.toStringTag], a.length, a.byteLength, ArrayBuffer.isView(a));
print(JSON.stringify(Object.getOwnPropertyDescriptor(new BigInt64Array([1n]), "0"), (k, v) => (typeof v === "bigint" ? v + "n" : v)));
const d = new BigInt64Array(1);
Object.defineProperty(d, "0", { value: 2n ** 64n + 9n });
print(d[0], t(() => Object.defineProperty(d, "0", { value: 1 })), t(() => Object.freeze(d)), Object.isFrozen(Object.freeze(new BigInt64Array(0))));
print(t(() => JSON.stringify(new BigInt64Array(1))), new Map([[new BigInt64Array([1n])[0], "one"]]).get(1n), new Set(new BigUint64Array([1n, 1n, 2n])).size);

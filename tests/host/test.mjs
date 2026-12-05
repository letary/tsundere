// A model in JS of tsun-dev's bridge `test` (TSUN_HOST=1, crates/dev/src/main.rs): each function
// converts its arguments by the rules of tsundere-vm's typed functions (`typed.rs`): the count of
// arguments first, then each argument in order (a number by ToNumber, a symbol or a BigInt refused
// with the function's own message, an object through its `valueOf`), then the call. What a case
// prints of these under node is the expected output of the engine.

const kind = (v) => {
  if (v === undefined) return "undefined";
  if (v === null) return "null";
  switch (typeof v) {
    case "boolean": return "a boolean";
    case "number": return "a number";
    case "string": return "a string";
    case "symbol": return "a symbol";
    case "bigint": return "a BigInt";
    case "function": return "a function";
  }
  if (Array.isArray(v)) return "an array";
  if (ArrayBuffer.isView(v) && !(v instanceof DataView)) {
    const n = v.constructor.name;
    return (n.startsWith("I") ? "an " : "a ") + n;
  }
  if (v instanceof ArrayBuffer) return "an ArrayBuffer";
  return "an object";
};
const need = (name, n, a) => {
  if (a.length < n) throw new TypeError(`${name}: ${n} argument${n === 1 ? "" : "s"} required, ${a.length} passed`);
};
const num = (name, v, i) => {
  if (typeof v === "symbol" || typeof v === "bigint") throw new TypeError(`${name}: argument ${i} is ${kind(v)}, not a number`);
  return +v;
};
const str = (name, v, i) => {
  if (typeof v === "symbol") throw new TypeError(`${name}: argument ${i} is a symbol, not a string`);
  return String(v);
};
const i64 = (x) => (x !== x ? 0n : x >= 2 ** 63 ? 2n ** 63n - 1n : x <= -(2 ** 63) ? -(2n ** 63n) : BigInt(Math.trunc(x)));
const u64 = (x) => (x !== x || x <= 0 ? 0n : x >= 2 ** 64 ? 2n ** 64n - 1n : BigInt(Math.trunc(x)));
const u32 = (x) => x >>> 0;
const i16 = (x) => (x << 16) >> 16;
const u8 = (x) => x & 255;

/** A function with the host function's `name` and `length` (the arguments it requires). */
const named = (f, name, length) => Object.defineProperties(f, { name: { value: name }, length: { value: length } });
/** `typed(name, convs, body)`: a function of these arguments, each converted by its rule, then `body`. */
const typed = (name, convs, body) =>
  named((...a) => {
    need(name, convs.length, a);
    const xs = convs.map((c, i) => c(name, a[i], i + 1));
    return body(...xs);
  }, name, convs.length);
const N = num;
const B = (name, v) => !!v;

export const sum4 = typed("sum4", [N, N, N, N], (id, x, y, z) => u32(id) + Math.fround(x) + Math.fround(y) + Math.fround(z));
export const ints = typed("ints", [N, N, N, N], (a, b, c, d) => `${a | 0} ${u32(b)} ${i16(c)} ${u8(d)}`);
export const ints2 = typed("ints2", [N, N, N, N], (a, b, c, d) => `${(a << 24) >> 24} ${b & 65535} ${i64(c)} ${u64(d)}`);
export const mul = typed("mul", [N, N], (a, b) => a * b);
export const f32 = typed("f32", [N], (x) => Math.fround(x));
export const neg = typed("neg", [N], (x) => -x);
export const half = typed("half", [N], (x) => Math.trunc((x | 0) / 2));
export const big = typed("big", [N], (x) => u32(x));
export const pick = typed("pick", [B, N, N], (c, a, b) => (c ? a : b));
export const not = typed("not", [B], (b) => !b);
let n = 0;
export const count = named(() => ++n, "count", 0);
export const sqrt = typed("sqrt", [N], (x) => {
  if (x >= 0) return Math.sqrt(x);
  throw new RangeError(`sqrt of ${x}`);
});
export const leafAdd = typed("leafAdd", [N, N], (a, b) => a + b);
export const twice = named((...a) => (a.length < 1 ? 0 : num("twice", a[0], 1) * 2), "twice", 1);
export const call = typed("call", [N], (x) => +globalThis.handler(x));
export const text = typed("text", [N, B], (a, b) => `${u32(a)}:${b}`);
let last = [0, 0, 0, 0];
export const set4 = typed("set4", [N, N, N, N], (id, x, y, z) => {
  last = [u32(id), Math.fround(x), Math.fround(y), Math.fround(z)];
});
export const set4Leaf = typed("set4Leaf", [N, N, N, N], (id, x, y, z) => {
  last = [u32(id), Math.fround(x), Math.fround(y), Math.fround(z)];
});
export const last4 = named(() => [...last], "last4", 0);
export const idU32 = typed("idU32", [N], (x) => u32(x));
export const idI16 = typed("idI16", [N], (x) => i16(x));
export const idU8 = typed("idU8", [N], (x) => u8(x));
export const idI64 = typed("idI64", [N], (x) => Number(i64(x)));
export const idU64 = typed("idU64", [N], (x) => Number(u64(x)));
export const idF32 = typed("idF32", [N], (x) => Math.fround(x));
export const flag = typed("flag", [B], (x) => x);
export const oddNaN = named(() => NaN, "oddNaN", 0);
export const len = typed("len", [str], (s) => [...s].length);
export const upper = typed("upper", [str], (s) => s.toUpperCase());
const view = (name, v, i) => {
  if (!(v instanceof Float32Array)) throw new TypeError(`${name}: argument ${i} is ${kind(v)}, not a Float32Array`);
  return v;
};
export const sumf = typed("sumf", [view], (xs) => xs.reduce((s, x) => s + x, 0));
export const fill = typed("fill", [view, N], (xs, v) => {
  xs.fill(Math.fround(v));
});
const fn = (name, v, i) => {
  if (typeof v !== "function") throw new TypeError(`${name}: argument ${i} is ${kind(v)}, not a function`);
  return v;
};
export const apply = typed("apply", [fn, N], (f, x) => +f(x));
export const orZero = named((...a) => (a[0] === undefined || a[0] === null ? 0 : num("orZero", a[0], 1)), "orZero", 0);
export const loose = named((...a) => a.length, "loose", 1);
export const echo = named((...a) => a[0], "echo", 1);
export const word = named(() => "word", "word", 0);
export const fail = typed("fail", [N], (x) => {
  if (x < 0) throw new TypeError(`fail ${x}`);
  return x + 1;
});
// Not in tsun-dev's bridge: an optional import a case tests absent.
export const absent = undefined;
export const absent2 = undefined;
// A 3-vector `Struct` result: an object of its fields, or an instance of the struct class the
// script names (`structClass`); a `Float32Array` result.
let structOf = null;
export const vec = typed("vec", [N], (x) => {
  const o = structOf ? Object.create(structOf.prototype) : {};
  o.x = Math.fround(x);
  o.y = 2;
  o.z = -1.5;
  return o;
});
export const arr3 = typed("arr3", [N], (x) => new Float32Array([x, 0.5, 2]));
export const structClass = named((c) => {
  structOf = c;
}, "structClass", 1);

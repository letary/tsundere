// @env: TSUN_HOST=1
// Calls of typed host functions (tsun-dev's `host`, TSUN_HOST=1) whose arguments are numbers and
// booleans: the interpreter's `CallH` sites calling the functions' fast entries, each site's first
// call through the generic call. Each call is made twice from its site, so both paths print.
// Under node (--bless) `host` is a model of the same functions in JS, by the conversion rules of
// the typed functions' table (tsundere-vm's `typed.rs`): the expected output.
const host = globalThis.host ?? model();
function model() {
  const num = (v) => +v;
  const i64 = (x) => (x !== x ? 0n : x >= 2 ** 63 ? 2n ** 63n - 1n : x <= -(2 ** 63) ? -(2n ** 63n) : BigInt(Math.trunc(x)));
  const u64 = (x) => (x !== x || x <= 0 ? 0n : x >= 2 ** 64 ? 2n ** 64n - 1n : BigInt(Math.trunc(x)));
  let n = 0;
  return {
    sum4: (id, x, y, z) => (num(id) >>> 0) + Math.fround(num(x)) + Math.fround(num(y)) + Math.fround(num(z)),
    ints: (a, b, c, d) => `${num(a) | 0} ${num(b) >>> 0} ${(num(c) << 16) >> 16} ${num(d) & 255}`,
    ints2: (a, b, c, d) => `${(num(a) << 24) >> 24} ${num(b) & 65535} ${i64(num(c))} ${u64(num(d))}`,
    mul: (a, b) => num(a) * num(b),
    f32: (x) => Math.fround(num(x)),
    neg: (x) => -num(x),
    half: (x) => Math.trunc((num(x) | 0) / 2),
    big: (x) => num(x) >>> 0,
    pick: (c, a, b) => {
      const [x, y] = [num(a), num(b)];
      return c ? x : y;
    },
    not: (b) => !b,
    count: () => ++n,
    leafAdd: (a, b) => num(a) + num(b),
    twice: (...a) => (a.length < 1 ? 0 : num(a[0]) * 2),
    text: (a, b) => `${num(a) >>> 0}:${!!b}`,
  };
}
const twice = (f) => {
  for (let k = 0; k < 2; k++) print(f());
};
// Doubles and int32s as they are; the widths of the integers.
twice(() => host.sum4(1, 2.5, 3.25, -4));
twice(() => host.sum4(-1, 0.1, 0.2, 0.3));
twice(() => host.mul(1.5, -2));
twice(() => host.mul(0.1, 3));
twice(() => host.f32(0.1));
twice(() => 1 / host.neg(0));
twice(() => 1 / host.neg(-0));
twice(() => host.half(7) + " " + host.half(-7));
for (const v of [0, -1, 1.9, -1.9, 0.5, -0.5, -0, 2147483647, 2147483648, -2147483648, -2147483649, 4294967295, 4294967296, 2 ** 53, 1e10, -1e15]) {
  twice(() => host.ints(v, v, v, v) + " | " + host.big(v));
}
// Past what the fast entry converts itself (NaN, the infinities, past 2^63): the ordinary call's.
for (const v of [NaN, Infinity, -Infinity, 1e19, -1e19, 2 ** 64, 2 ** 70]) {
  twice(() => host.ints(v, v, v, v) + " | " + host.big(v));
}
for (const v of [0, -1, 200, -129, 65535, 65536, 1e18, 2 ** 63, -(2 ** 63), 2 ** 64, NaN, -0.9]) {
  twice(() => host.ints2(v, v, v, v));
}
// Booleans: ToBoolean of anything, no number needed.
for (const c of [0, 1, -0, NaN, "", "x", null, undefined, {}, [], true, false, Symbol("s"), 0n, 1n]) {
  twice(() => host.pick(c, 1, 2) + " " + host.not(c) + " " + host.text(3, c));
}
// No argument, a leaf, `Missing::Empty`.
twice(() => host.count());
twice(() => host.leafAdd(2, 0.25));
twice(() => host.twice() + " " + host.twice(21));
// A hot site, and one site with a fresh argument each time.
let s = 0;
for (let i = 0; i < 1000; i++) s += host.mul(i, 0.5) + host.sum4(i, i, 0.5, -i);
print(s);
let t = "";
for (let i = -3; i < 4; i++) t += host.ints(i * 1e9, i * 1e9, i * 40000, i * 100) + ";";
print(t);

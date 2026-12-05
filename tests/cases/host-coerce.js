// @env: TSUN_HOST=1
// Arguments of typed host functions (tsun-dev's `host`, TSUN_HOST=1) that are no numbers, at
// sites the interpreter has made `CallH` (a first call of numbers each): the fast entry takes
// none of them and the ordinary call converts them, with its order of conversions, its
// `valueOf` calls, its messages and its rule for too few arguments. Under node (--bless) `host`
// is a model of the same functions in JS (the typed functions' table): the expected output.
const host = globalThis.host ?? model();
function model() {
  const what = (v) => (typeof v === "symbol" ? "a symbol" : typeof v === "bigint" ? "a BigInt" : null);
  const num = (name, v, i) => {
    if (what(v)) throw new TypeError(`${name}: argument ${i} is ${what(v)}, not a number`);
    return +v;
  };
  const need = (name, n, a) => {
    if (a.length < n) throw new TypeError(`${name}: ${n} argument${n === 1 ? "" : "s"} required, ${a.length} passed`);
  };
  return {
    sum4: (...a) => {
      need("sum4", 4, a);
      const [id, x, y, z] = a.map((v, i) => (i < 4 ? num("sum4", v, i + 1) : 0));
      return (id >>> 0) + Math.fround(x) + Math.fround(y) + Math.fround(z);
    },
    mul: (...a) => {
      need("mul", 2, a);
      const x = num("mul", a[0], 1);
      return x * num("mul", a[1], 2);
    },
    ints: (...a) => {
      need("ints", 4, a);
      const [p, q, r, s] = [0, 1, 2, 3].map((i) => num("ints", a[i], i + 1));
      return `${p | 0} ${q >>> 0} ${(r << 16) >> 16} ${s & 255}`;
    },
    twice: (...a) => (a.length < 1 ? 0 : num("twice", a[0], 1) * 2),
    pick: (...a) => {
      need("pick", 3, a);
      const [x, y] = [num("pick", a[1], 2), num("pick", a[2], 3)];
      return a[0] ? x : y;
    },
  };
}
const log = [];
const obj = (name, v) => ({
  valueOf() {
    log.push(name);
    return v;
  },
});
const show = (f) => {
  try {
    return String(f());
  } catch (e) {
    return `${e.name}: ${e.message}`;
  }
};
// Each site's first call is of numbers (it makes the site `CallH`); the second is the one shown.
function at(f, args) {
  show(() => f(1, 2, 3, 4));
  log.length = 0;
  const r = show(() => f(...args));
  print(r, "|", log.join(","));
}
const sum4 = (a, b, c, d) => host.sum4(a, b, c, d);
const ints = (a, b, c, d) => host.ints(a, b, c, d);
const mul = (a, b) => host.mul(a, b);
const pick = (a, b, c) => host.pick(a, b, c);
// `valueOf` runs once per argument, in order, after the numbers before it are read.
at(sum4, [obj("a", 1), 2, obj("c", 3.5), obj("d", -1)]);
at(ints, [obj("a", -1.5), obj("b", 2 ** 32 + 5), "70000", true]);
at(mul, ["3", obj("b", 4)]);
at(pick, [obj("c", 0), obj("a", 1), obj("b", 2)]);
// Strings, undefined, null, booleans, arrays and dates convert by ToNumber.
at(sum4, ["12", " 0x10 ", "", "1e3"]);
at(sum4, [undefined, null, true, false]);
at(ints, [[7], [], ["8"], new Date(5)]);
at(sum4, [{}, 1, 2, 3]);
// A symbol or a BigInt is refused, after the arguments before it were converted.
at(sum4, [obj("a", 1), Symbol("s"), obj("c", 3), 4]);
at(sum4, [1, 2, 3, 5n]);
at(mul, [Symbol.iterator, obj("b", 1)]);
// What a `valueOf` throws is thrown on; the arguments after it are not converted.
at(sum4, [1, { valueOf() { throw new RangeError("from valueOf") } }, obj("c", 3), 4]);
// Too few arguments: a TypeError, or the empty value (`Missing::Empty`); more are not converted.
at((a, b) => host.sum4(a, b), [1, 2]);
at(() => host.mul(), []);
for (let k = 0; k < 2; k++) {
  log.length = 0;
  print(show(() => host.twice()), show(() => host.twice(obj("x", 4))), log.join(","));
}
at((a, b, c, d) => host.mul(a, b, c, d), [3, 4, obj("extra", 1), Symbol("unused")]);
at((a, b, c, d) => host.mul(a, b, c, d), [obj("a", 3), 4, obj("extra", 1), Symbol("unused")]);
// The same site alternating numbers and objects.
const site = (x) => host.mul(x, 2);
let out = "";
for (let i = 0; i < 6; i++) out += site(i % 2 ? obj("o" + i, i) : i) + " ";
print(out, log.join(","));

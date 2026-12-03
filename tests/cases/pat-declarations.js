// Destructuring declarations: array and object patterns, nested, defaults (evaluated only when
// the value is undefined, not for null; with side effects; reading earlier names), holes, rest in
// arrays and objects (also nested and empty), computed and quoted and numeric keys, strings by
// code point, a key read once, the source evaluated once, closures over pattern bindings, and the
// errors for undefined / null sources and for a name read in its dead zone.
const [a, b, c] = [1, 2, 3];
print(a, b, c);
const [d, , e, , f] = [1, 2, 3, 4];
print(d, e, f);
const [g = 10, h = 20, i = 30] = [undefined, null];
print(g, h, i);
const [first, ...rest] = [1, 2, 3, 4];
print(first, rest.length, rest.join());
const [...all] = "ab💩";
print(all.length, all.join("|"));
const [x1, [x2, [x3]], { x4 }] = [1, [2, [3]], { x4: 4 }];
print(x1, x2, x3, x4);
const [only] = [];
print(only);
const [r0, ...rEmpty] = [1];
print(r0, rEmpty.length);
// Object patterns.
const { p, q: qq, r = "default", s: { t } = { t: "inner default" } } = { p: 1, q: 2 };
print(p, qq, r, t);
const { "quoted key": qk, 0: zero, [`com` + "puted"]: comp } = { "quoted key": "Q", 0: "Z", computed: "C" };
print(qk, zero, comp);
const { length } = "hello";
print(length);
const { 1: second } = ["a", "b"];
print(second);
const { m, ...others } = { m: 1, n: 2, o: 3, 1: "one" };
print(m, others.n, others.o, others[1]);
let restKeys = "";
for (const k in others) restKeys += k;
print(restKeys);
const { ...copy } = { u: 1, v: { w: 2 } };
print(copy.u, copy.v.w);
const { ...fromArray } = [7, 8];
print(fromArray[0], fromArray[1], fromArray.length);
const { ...fromString } = "hi";
print(fromString[0], fromString[1]);
// Defaults run only when needed, left to right, and see the names before them.
let log = "";
function side(v) {
  log += v;
  return v;
}
const [s1 = side("A"), s2 = side("B"), s3 = side("C")] = [1, undefined, 3];
print(s1, s2, s3, log);
log = "";
const { k1 = side("k1"), k2 = k1 + 1, k3 = k2 * 10 } = { k1: 5 };
print(k1, k2, k3, log);
// Each key is read once, in order, after the source is evaluated once.
log = "";
function src() {
  log += "src ";
  return { a1: 1, a2: 2 };
}
function key(k) {
  log += "key:" + k + " ";
  return k;
}
const { [key("a2")]: v2, [key("a1")]: v1 } = src();
print(v1, v2, log.slice(0, log.length - 1));
// A name after the default that reads it is still in its dead zone.
try {
  const [early = late, late] = [];
  print("never", early, late);
} catch (err) {
  print(err.name);
}
// Closures keep pattern bindings (cells), one per iteration in a loop.
const fs = [];
for (let n = 0; n < 3; n++) {
  const [sq, { neg }] = [n * n, { neg: -n }];
  fs.push(() => sq + neg);
}
print(fs.map((fn) => fn()).join());
// undefined and null cannot be destructured.
for (const bad of [undefined, null]) {
  try {
    const { z } = bad;
    print("never", z);
  } catch (err) {
    print(err instanceof TypeError);
  }
  try {
    const {} = bad;
    print("never");
  } catch (err) {
    print(err instanceof TypeError);
  }
}
// A number or a boolean is destructured as an object (its properties are undefined).
const { nope } = 5;
print(nope);
// let patterns can be assigned later; module-level ones are module slots.
let [la, lb] = [1, 2];
la += 10;
print(la, lb);

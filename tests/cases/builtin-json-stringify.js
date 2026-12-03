// JSON.stringify: primitives, objects (own enumerable properties in JS's order), arrays, nesting;
// undefined and functions are left out of objects and are null in arrays; non-finite numbers are
// null; strings are quoted with JSON's escapes (a lone surrogate as \uXXXX); the indent argument;
// toJSON; the replacer as a list of names and as a function; a cycle is a TypeError naming the
// path, as V8 does.
const show = (v) => JSON.stringify(v);
function check(f) {
  try {
    return f();
  } catch (e) {
    return e.name + ": " + e.message;
  }
}
const nan = 0 / 0;
const inf = 1 / 0;
// primitives
print(JSON.stringify(1), JSON.stringify(-0), JSON.stringify(1.5e300), JSON.stringify(1e21), JSON.stringify(1e-7), JSON.stringify(nan), JSON.stringify(-inf));
print(JSON.stringify(true), JSON.stringify(false), JSON.stringify(null), JSON.stringify("s"), JSON.stringify(""), JSON.stringify(undefined), JSON.stringify(() => 1), JSON.stringify());
print(typeof JSON.stringify(undefined), typeof JSON.stringify(Math.max), typeof JSON.stringify(null));
// strings: escapes
print(JSON.stringify("a\"b\\c/d"), JSON.stringify("\b\f\n\r\t"), JSON.stringify("\u0000\u0001\u001f\u007f\u0080"), JSON.stringify("é日😀"));
print(JSON.stringify("\ud800"), JSON.stringify("\udc00x"), JSON.stringify("x\ud83d"), JSON.stringify("😀"), JSON.stringify("\ude00\ud83d"), JSON.stringify("  "));
// objects and arrays
print(JSON.stringify({}), JSON.stringify([]), JSON.stringify([[]]), JSON.stringify({ a: {} }), JSON.stringify([{}, [], [[1]]]));
print(JSON.stringify({ b: 1, 2: "two", a: [1, "x", null, true, false], 1: { c: -2.5 } }));
print(JSON.stringify({ u: undefined, f: () => 1, n: null, nan: nan, i: inf, z: -0, m: Math.max }), JSON.stringify([undefined, () => 1, nan, inf, -0, Math.max]));
print(JSON.stringify({ "a\"b": 1, "": 2, "\n": 3, "日": 4 }), JSON.stringify([new Error("e"), new TypeError("t")]), JSON.stringify({ e: new Error("x") }));
print(JSON.stringify(Math), JSON.stringify(JSON), JSON.stringify(Array.prototype.map), JSON.stringify({ m: Math }), JSON.stringify("abc".length));
const big = [];
for (let i = 0; i < 20; i++) big.push(i % 3 === 0 ? { i: i } : i * 1.5);
print(JSON.stringify(big));
// indent
const doc = { a: [1, { b: 2 }, []], c: {}, d: "x", e: [[]] };
print(JSON.stringify(doc, null, 2));
print(JSON.stringify(doc, null, "--"));
print(JSON.stringify([1, [2, [3]]], null, 1), JSON.stringify({ a: 1 }, null, 20) === JSON.stringify({ a: 1 }, null, 10));
print(JSON.stringify({ a: 1 }, null, 0), JSON.stringify({ a: 1 }, null, -3), JSON.stringify({ a: 1 }, null, 1.9), JSON.stringify({ a: 1 }, null, ""), JSON.stringify({ a: 1 }, null, true), JSON.stringify({ a: 1 }, null, null));
print(JSON.stringify({ a: [1] }, null, "12345678901234"), JSON.stringify({ a: [1] }, null, "\t"), JSON.stringify({ a: 1 }, null, nan), JSON.stringify([], null, 2), JSON.stringify({}, null, 2));
print(JSON.stringify({ a: { b: { c: [1, 2] } } }, null, "日"));
// toJSON: called with the key, `this` the value; only on objects
const withToJSON = {
  date: { toJSON: function (k) {
    return "D:" + k;
  } },
  list: [{ toJSON: function (k) {
    return typeof k + k;
  } }],
  nested: { toJSON: function () {
    return { inner: { toJSON: function (k) {
      return [k];
    } } };
  } },
  notCallable: { toJSON: 5 },
  gone: { toJSON: function () {
    return undefined;
  } },
};
print(JSON.stringify(withToJSON));
print(JSON.stringify({ toJSON: function (k) {
  return "top" + k + (this.toJSON !== undefined);
} }), JSON.stringify([1, 2], null, 0));
// the replacer as a list of names: strings and numbers, deduplicated, in its order; not for arrays
const obj = { a: 1, b: 2, 1: "one", c: { a: 3, d: 4 }, e: [{ a: 5, x: 6 }] };
print(JSON.stringify(obj, ["c", "a", 1, "a", "e", {}, true, null, "missing"]), JSON.stringify(obj, []), JSON.stringify([obj.c], ["d"]));
print(JSON.stringify({ 1: "x", "1.5": "y" }, [1.5, 1]), JSON.stringify(obj, ["b"], 2));
// the replacer as a function: (key, value) with `this` the holder, the top holder {"": value}
const log = [];
const out = JSON.stringify({ a: 1, b: [2, { c: 3 }], f: "x" }, function (k, v) {
  log.push(JSON.stringify(k) + ":" + typeof v + ":" + (k === "" ? JSON.stringify(Object.keys(this)) : typeof this));
  if (k === "f") return undefined;
  return typeof v === "number" ? v * 10 : v;
});
print(out);
print(log.join(" "));
print(JSON.stringify(5, (k, v) => v + 1), JSON.stringify({ a: 1 }, () => undefined), JSON.stringify([1, 2], (k, v) => (k === "0" ? undefined : v)));
print(JSON.stringify({ a: 1 }, (k, v) => (k === "" ? [v, v] : v)), JSON.stringify({ a: 1 }, (k, v) => (k === "a" ? { deep: v } : v), 1));
print(JSON.stringify({ a: [1] }, "not a replacer"), JSON.stringify({ a: [1] }, 5), JSON.stringify({ a: [1] }, { a: 1 }));
// cycles
function cyc(make) {
  const parts = make();
  const msg = check(() => JSON.stringify(parts[0]));
  parts[1]();
  return msg;
}
print(cyc(() => {
  const o = { a: 1 };
  o.self = o;
  return [o, () => (o.self = null)];
}));
print(cyc(() => {
  const o = { a: { b: {} } };
  o.a.b.c = o;
  return [o, () => (o.a.b.c = null)];
}));
print(cyc(() => {
  const a = [1, [2]];
  a[1].push(a);
  return [a, () => a[1].pop()];
}));
print(cyc(() => {
  const a = [];
  a.push(a);
  return [a, () => a.pop()];
}));
print(cyc(() => {
  const o = { list: [{ x: 1 }] };
  o.list[0].back = o.list;
  return [o, () => (o.list[0].back = null)];
}));
print(cyc(() => {
  const o = { a: { b: { c: { d: {} } } } };
  o.a.b.c.d.e = o.a;
  return [o, () => (o.a.b.c.d.e = null)];
}));
print(cyc(() => {
  const o = { a: { b: { c: { d: { e: {} } } } } };
  o.a.b.c.d.e.f = o;
  return [o, () => (o.a.b.c.d.e.f = null)];
}));
print(cyc(() => {
  const o = { a: { b: { c: { d: {} } } } };
  o.a.b.c.d.e = o;
  return [o, () => (o.a.b.c.d.e = null)];
}));
print(cyc(() => {
  const e = new TypeError("t");
  e.self = { back: e };
  return [{ err: e }, () => (e.self = null)];
}));
print(cyc(() => {
  const o = {};
  o[""] = o;
  return [o, () => (o[""] = null)];
}));
// the same object twice is not a cycle
const shared = { s: 1 };
print(JSON.stringify([shared, shared, { x: shared }]));
// deep nesting: fine, until the stack runs out (a RangeError)
let deep = [];
for (let i = 0; i < 100; i++) deep = [deep];
print(JSON.stringify(deep).length);
let tooDeep = [];
for (let i = 0; i < 100000; i++) tooDeep = [tooDeep];
print(check(() => JSON.stringify(tooDeep)));
print(JSON.stringify.length, JSON.stringify.name, JSON.parse.length, JSON.parse.name, typeof JSON);

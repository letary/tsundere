// JSON's fast paths against its generic ones: `stringify` with a replacer that returns its value
// and `parse` with a reviver that returns its value take the generic path and must give what the
// call without them gives; a number's value is ToNumber of its text, however it was read.

const same = (a, b) => (Object.is(a, b) ? "same" : `DIFFERENT: ${String(a)} / ${String(b)}`);

// --- Numbers: the text of each, parsed, against Number(text).
const numbers = [
  "0", "-0", "0.0", "-0.0", "0e0", "0E+5", "-0e-5", "1", "-1", "9", "10", "123456789",
  "2147483647", "2147483648", "-2147483648", "-2147483649", "4294967295", "4294967296",
  "9007199254740991", "9007199254740992", "9007199254740993", "9007199254740994",
  "18014398509481984", "9999999999999999999", "18446744073709551615", "18446744073709551616",
  "99999999999999999999999999", "123456789012345678901234567890",
  "0.1", "0.2", "0.3", "0.5", "1.5", "1.50", "1.0", "-1.0", "3.14159", "2.718281828459045",
  "0.30000000000000004", "0.1e1", "1e0", "1e1", "1e22", "1e23", "1E22", "1e+22", "1e-22",
  "1e-23", "9007199254740992e22", "9007199254740993e22", "9007199254740992e-22",
  "123456789012345.678", "1234567890123456.78", "12345678901234567.8", "0.000001", "0.0000001",
  "1e21", "1e-7", "1.7976931348623157e308", "1.7976931348623159e308", "1e309", "-1e309",
  "5e-324", "4.9e-324", "2.4703282292062328e-324", "2.5e-324", "1e-400", "-1e-400",
  "2.2250738585072011e-308", "2.2250738585072014e-308", "1e99999999999999999999",
  "1e-99999999999999999999", "0e99999999999999999999", "0.00000000000000000000000000001",
  "100000000000000000000000000000e-29", "0.0000000000000000000000000000000000001e37",
  "8.5", "8.25", "1234.5678", "0.37", "36999.63", "1.25e2", "125e-2", "5e-1", "4.35", "0.07",
  "179769313486231570000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
];
for (const t of numbers) {
  const v = JSON.parse(t);
  print(t.length > 40 ? t.slice(0, 40) + "..." : t, "=>", Object.is(v, -0) ? "-0" : String(v), same(v, Number(t)));
}
// Many of them, in an array and as members, with whitespace around: only the count is printed.
{
  let seed = 20261222;
  const next = () => (seed = (Math.imul(seed, 1103515245) + 12345) & 0x7fffffff);
  const texts = [];
  for (let i = 0; i < 4000; i++) {
    const digits = 1 + (next() % 21);
    let t = next() % 4 === 0 ? "-" : "";
    let int = "";
    for (let k = 0; k < digits; k++) int += String(next() % 10);
    int = int.replace(/^0+(?=\d)/, "");
    t += int;
    if (next() % 2 === 0) {
      t += ".";
      const frac = 1 + (next() % 20);
      for (let k = 0; k < frac; k++) t += String(next() % 10);
    }
    if (next() % 3 === 0) t += (next() % 2 ? "e" : "E") + ["", "+", "-"][next() % 3] + String(next() % 40);
    texts.push(t);
  }
  const arr = JSON.parse("[ " + texts.join(" ,\n\t") + " ]");
  const obj = JSON.parse("{" + texts.map((t, i) => `"k${i}": ${t}`).join(",") + "}");
  let bad = 0;
  for (let i = 0; i < texts.length; i++) {
    const want = Number(texts[i]);
    if (!Object.is(arr[i], want) || !Object.is(obj["k" + i], want)) bad++;
  }
  print("generated numbers:", texts.length, "wrong:", bad);
  // The same text as a string of 16-bit units.
  const wide = JSON.parse('["\u4e2d", ' + texts.join(",") + "]");
  bad = 0;
  for (let i = 0; i < texts.length; i++) if (!Object.is(wide[i + 1], Number(texts[i]))) bad++;
  print("in a wide text:", wide[0], "wrong:", bad);
}
for (const t of ["-", "-a", "01", "-01", "1.", "1.e1", ".5", "1e", "1e+", "1e-", "+1", "1..2", "0x10", "1e1.5", "--1", "1 2", "\u4e2d-", "\u4e2d1."]) {
  try {
    print(JSON.stringify(t), "=>", JSON.parse(t));
  } catch (e) {
    print(JSON.stringify(t), "throws", e.name + ":", e.message);
  }
}

// --- Strings: every unit below 0x100 and around the surrogates, quoted and read back.
{
  let narrow = "";
  for (let c = 0; c < 0x100; c++) narrow += String.fromCharCode(c);
  const q = JSON.stringify(narrow);
  print(q.length, q.slice(0, 120));
  print(q.slice(120));
  print("back:", same(JSON.parse(q), narrow));
  const wides = [
    "\u4e2d\u6587", "a\u4e2d\"b\\c\n\u0001\u001f\u007f\u0080\u00ff\u0100", "\ud83d\ude00", "x\ud83d\ude00y",
    "\ud83d", "\ude00", "\ude00\ud83d", "\ud83d\ud83d\ude00", "\ud83d\ude00\ude00", "a\ud800", "\udfffa",
    "\ud800\u4e2d", "\u4e2d\udbff\udc00\u4e2d", "\ud7ff\ue000", "\u2028\u2029", "\u4e2d\"", "\"\u4e2d", "\u4e2d\u0000",
  ];
  for (const w of wides) {
    const t = JSON.stringify(w);
    print(t, same(JSON.parse(t), w), same(JSON.stringify(w, (k, v) => v), t));
  }
  print(JSON.stringify({ "\u4e2d\n": "\ud800", 'a"b': "\u0007" }));
  print(JSON.stringify("x".repeat(70000)).length, JSON.stringify("\n".repeat(1000) + "\u4e2d").length);
  print(same(JSON.parse(JSON.stringify("a\tb".repeat(5000))), "a\tb".repeat(5000)));
}

// --- Values: what `stringify` writes of each, alone, with the generic path, and read back.
class Point {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
  get norm() {
    return Math.hypot(this.x, this.y);
  }
}
class Stamped {
  constructor(n) {
    this.n = n;
  }
  toJSON(key) {
    return { stamped: this.n, key };
  }
}
const getter = { a: 1, get b() { return [this.a, "got"]; }, c: 3 };
const hidden = Object.defineProperty({ shown: 1 }, "hidden", { value: 2, enumerable: false });
const late = { a: 1, get b() { delete this.c; this.d = 4; return 2; }, c: 3 };
const indexed = { b: 1, 2: "two", a: 2, 0: "zero", "-1": "minus", "01": "padded", 1: "one" };
const many = {};
for (let i = 0; i < 100; i++) many["key" + ((i * 37) % 100)] = i;
delete many.key37;
const sparse = [1, , 3];
sparse.length = 5;
const tagged = [1, 2];
tagged.extra = "not written";
const nullProto = Object.assign(Object.create(null), { a: 1, b: [2] });
const inherited = Object.create({ up: 1 }, { own: { value: 2, enumerable: true } });
const sym = { [Symbol("s")]: 1, plain: Symbol("v"), f() {}, u: undefined, n: null };
const frozen = Object.freeze({ a: Object.freeze([1, 2]), b: Object.seal({ c: 1 }) });
const values = [
  null, true, false, 0, -0, 1, -1, 1.5, 1e21, 1e-7, NaN, Infinity, -Infinity, 2147483648, "", "s",
  [], {}, [[]], [{}], { a: [] }, { a: {} }, [null, undefined, () => 1, Symbol("x")],
  { a: 1, b: "two", c: [3, 4.5, "five"], d: { e: null, f: true, g: { h: [] } } },
  new Point(3, 4), [new Point(1, 2), new Point(3, 4)],
  getter, hidden, indexed, many, sparse, tagged, nullProto, inherited, sym, frozen,
  new Date(0), [new Number(1), new String("s"), new Boolean(false), Object(1n).constructor === BigInt ? "bigint wrapper" : 0],
  new Map([[1, 2]]), new Set([1]), new Uint8Array([1, 2, 3]), new Float64Array([0.5, -0]), /re/g, new Error("e"),
  [1, 2, 3], [1.5, 2.5], [0.1, 1, -0, 1e300], ["a", 1, null], new Array(3), Array.from({ length: 3 }, (_, i) => i * 0.5),
  { length: 2, 0: "a", 1: "b" }, (() => { const o = { z: 1 }; o.y = 2; delete o.z; o.z = 3; return o; })(),
  { __proto__: null, x: 1 }, JSON.parse('{"__proto__": 1, "a": 2}'), { ["__proto__"]: 5 },
];
for (const v of values) {
  const a = JSON.stringify(v);
  const b = JSON.stringify(v, (k, x) => x);
  const c = JSON.stringify(v, null, 0);
  const d = JSON.stringify({ in: [v] });
  print(a, same(a, b), same(a, c), a === undefined ? same(d, '{"in":[null]}') : same(d, `{"in":[${a}]}`));
  if (a !== undefined) {
    const back = JSON.stringify(JSON.parse(a));
    const viaReviver = JSON.stringify(JSON.parse(a, (k, x) => x));
    print("  back:", same(back, viaReviver), back === a ? "" : back);
  }
}
// `toJSON` gets the key, and a getter that changes its object changes what a second walk sees.
print(JSON.stringify(new Stamped(1)), JSON.stringify([new Stamped(2), { s: new Stamped(3) }]), JSON.stringify({ in: [new Stamped(4)] }));
print(JSON.stringify(late), JSON.stringify(late), JSON.stringify([late]));
print(JSON.stringify(values.slice(0, 40), null, 2) === JSON.stringify(values.slice(0, 40), (k, x) => x, 2));
print(JSON.stringify({ a: [1, { b: 2 }], c: {} , d: []}, null, "\t"));

// --- What changes under a walk, or before one.
{
  const o = { a: 1, b: { c: 2 } };
  const list = [o, o, { o }];
  print(JSON.stringify(list));
  Object.prototype.toJSON = function () { return "from Object.prototype"; };
  print(JSON.stringify(list), JSON.stringify({}), JSON.stringify([{}]));
  delete Object.prototype.toJSON;
  print(JSON.stringify(list));
  Array.prototype.toJSON = function () { return "an array of " + this.length; };
  print(JSON.stringify(list), JSON.stringify({ a: [] }));
  delete Array.prototype.toJSON;
  Number.prototype.toJSON = function () { return "never called"; };
  String.prototype.toJSON = function () { return "never called"; };
  print(JSON.stringify([1, "s", { n: 2 }]));
  delete Number.prototype.toJSON;
  delete String.prototype.toJSON;
  Array.prototype[1] = "from the prototype";
  print(JSON.stringify([0, , 2]));
  delete Array.prototype[1];
  Object.prototype.inherited = 1;
  print(JSON.stringify({ own: 1 }), JSON.stringify(JSON.parse('{"inherited": 2}')));
  delete Object.prototype.inherited;
  Point.prototype.toJSON = function () { return `(${this.x}, ${this.y})`; };
  print(JSON.stringify([new Point(1, 2), { p: new Point(3, 4) }]));
  delete Point.prototype.toJSON;
  print(JSON.stringify([new Point(1, 2)]));
  // A getter met mid-walk changes what comes after it.
  const arr = [1, 2, 3, 4];
  const trap = { a: 1, get b() { arr.length = 2; arr.push("pushed"); shared.x = "changed"; return 2; }, arr };
  const shared = { x: "first" };
  print(JSON.stringify([shared, trap, shared, arr]));
  const proxied = new Proxy({ a: 1, b: [2] }, { get: (t, k) => (k === "a" ? "trapped" : t[k]) });
  print(JSON.stringify({ p: proxied, in: [proxied] }));
  const cyc = { name: "cyc", items: [{ ok: 1 }] };
  cyc.items.push({ back: cyc });
  try {
    JSON.stringify(cyc);
  } catch (e) {
    print(e.name + ": " + e.message);
  }
  try {
    JSON.stringify([1n]);
  } catch (e) {
    print(e.name + ": " + e.message);
  }
  try {
    JSON.stringify({ deep: { n: 1n } });
  } catch (e) {
    print(e.name + ": " + e.message);
  }
}

// --- What a getter met mid-walk changes for the plain objects and arrays around it and after it.
{
  // Each line: the plain call, then whether the generic path (an identity replacer) gives the same.
  // `after` undoes what a getter did to a prototype, after each of the two calls.
  const both = (label, make, after = () => {}) => {
    const a = JSON.stringify(make());
    after();
    const b = JSON.stringify(make(), (k, x) => x);
    after();
    print(label, a, same(a, b));
  };
  class Point {
    constructor(x, y) {
      this.x = x;
      this.y = y;
    }
  }
  both("toJSON on Object.prototype, mid-walk:", () => [{ a: 1 }, { get g() { Object.prototype.toJSON = function (k) { return "late " + k; }; return 1; } }, { b: 2 }, [{ c: 3 }], []], () => delete Object.prototype.toJSON);
  both("toJSON on a class's prototype, mid-walk:", () => [new Point(1, 2), { get g() { Point.prototype.toJSON = function () { return [this.x]; }; return 0; } }, new Point(3, 4), { p: new Point(5, 6) }], () => delete Point.prototype.toJSON);
  both("toJSON on Array.prototype, mid-walk:", () => [[1], { get g() { Array.prototype.toJSON = function () { return "arr" + this.length; }; return 0; } }, [2, 3], { a: [] }], () => delete Array.prototype.toJSON);
  both("toJSON as a getter of Object.prototype:", () => {
    let n = 0;
    Object.defineProperty(Object.prototype, "toJSON", { get() { n++; return undefined; }, configurable: true });
    return [{ a: 1 }, { b: { c: 2 } }, { get count() { return n; } }];
  }, () => delete Object.prototype.toJSON);
  Object.prototype.toJSON = 5;
  both("a toJSON that is no function:", () => [{ a: 1 }, [2]]);
  delete Object.prototype.toJSON;
  both("an own toJSON that is no function:", () => ({ toJSON: 1, a: 2, b: { toJSON: null } }));
  // The object being walked changed by a getter of a member's value.
  both("a later key deleted, one changed:", () => {
    const parent = { a: { get g() { delete parent.b; parent.c = "changed"; return 1; } }, b: 2, c: 3 };
    return parent;
  });
  both("a later value replaced:", () => {
    const parent = { a: { get g() { parent.b = { now: "new" }; return 1; } }, b: "old" };
    return [parent, parent];
  });
  both("a later key made a getter:", () => {
    const parent = { a: { get g() { Object.defineProperty(parent, "b", { get() { return "from the getter"; }, enumerable: true }); return 1; } }, b: "data" };
    return parent;
  });
  both("a later key made hidden:", () => {
    const parent = { a: { get g() { Object.defineProperty(parent, "b", { enumerable: false }); return 1; } }, b: "data", c: 3 };
    return parent;
  });
  both("the array being walked cut short:", () => {
    const arr = [{ get g() { arr.length = 1; return 1; } }, 2, { x: 3 }];
    return arr;
  });
  Array.prototype[2] = "from the prototype";
  both("cut short, an index on the prototype:", () => {
    const arr = [{ get g() { arr.length = 1; return 1; } }, 2, { x: 3 }];
    return { arr };
  });
  delete Array.prototype[2];
  both("the array being walked grown:", () => {
    const arr = [{ get g() { arr.push("pushed", { y: 1 }); return 1; } }, 2];
    return [arr, arr];
  });
  both("an element replaced:", () => {
    const arr = [{ get g() { arr[1] = { z: [1, 2] }; arr[2] = null; return 1; } }, "old", "old"];
    return arr;
  });
  // What the walk is inside, taken from where it was found: it is still written whole.
  both("a holder let go:", () => {
    const holder = { x: { y: { get g() { holder.x = null; return 1; }, z: [1, 2, { w: "three" }] }, after: "kept" } };
    return holder;
  });
  both("an array let go:", () => {
    const holder = { list: [{ a: 1 }, { get g() { holder.list = []; return 2; } }, { c: 3 }, "end"] };
    return holder;
  });
  // A new prototype (the epoch moves) and a frozen object made between two visits.
  both("an object made a prototype mid-walk:", () => {
    const later = { x: 1, y: [2] };
    return [later, { get g() { Object.create(later); Object.freeze(later); return 0; } }, later, { later }];
  });
  // A dictionary object (past 64 keys) changed in place by a getter below it.
  both("a dictionary object changed in place:", () => {
    const big = { mid: { get g() { delete big.k69; big.k68 = "changed"; big.added = "new"; return 1; } } };
    for (let i = 0; i < 70; i++) big["k" + i] = i;
    return big;
  });
  both("dictionary objects with deleted and integer keys:", () => {
    const list = [];
    for (let j = 0; j < 3; j++) {
      const d = {};
      for (let i = 0; i < 80; i++) d[i % 2 ? "n" + i : i] = i * j;
      delete d.n3;
      delete d[4];
      d.n3 = "again";
      list.push(d);
    }
    return list;
  });
  both("integer keys of a class's instance:", () => {
    class K {
      constructor() {
        this.b = 1;
        this[2] = "two";
        this.a = 3;
        this[0] = "zero";
        this["01"] = "not an index";
        this[4294967295] = "not an index either";
      }
    }
    return [new K(), new K()];
  });
  both("frozen and sealed:", () => [Object.freeze([{ a: 1 }, [2]]), Object.seal({ b: [3], c: Object.freeze({}) }), Object.preventExtensions([4, 5])]);
  both("wrappers and exotics inside plain values:", () => ({ n: new Number(3), s: new String("x"), b: new Boolean(true), d: new Date(0), m: new Map(), t: new Uint8Array(2), e: new Error("e"), r: /x/, list: [Object(1), Object("s")] }));
  both("functions, symbols, undefined:", () => ({ f() {}, s: Symbol(), u: undefined, list: [function () {}, Symbol(), undefined], k: class {} }));
  both("one object in many places:", () => {
    const o = { a: [1, { b: 2 }] };
    return { o, list: [o, o, [o]], again: o };
  });
  both("a null prototype, nested:", () => Object.assign(Object.create(null), { a: Object.assign(Object.create(null), { b: [1] }) }));
  both("strings that need escapes as keys and values:", () => ({ 'a"b': "c\\d", "\n": "\u0001\u001f", "\u2028": "\ud800", "\u4e2d": { "\u6587": "x" } }));
  // The same values with a gap, the generic path in between.
  const nested = { a: [1, { b: [] }, {}], g: { get inner() { return { c: [{ d: 1 }], e: {} }; } }, z: "end" };
  for (const space of [2, "\t", "--", 0, ""]) {
    const a = JSON.stringify(nested, null, space);
    print(JSON.stringify(a), same(a, JSON.stringify(nested, (k, x) => x, space)));
  }
}

// --- Cycles: closed on the plain walk, in the generic steps below it, and through both.
{
  const cycle = (label, make) => {
    for (const replacer of [undefined, (k, x) => x]) {
      try {
        JSON.stringify(make(), replacer);
        print(label, "no error");
      } catch (e) {
        print(label, e.name + ": " + e.message);
      }
    }
  };
  cycle("plain:", () => {
    const a = { name: "a", items: [{ ok: 1 }] };
    a.items.push({ back: a });
    return a;
  });
  cycle("plain, deep:", () => {
    const a = { b: { c: { d: { e: { f: [] } } } } };
    a.b.c.d.e.f.push(a.b);
    return [a];
  });
  cycle("through a getter:", () => {
    const a = { name: "a" };
    const b = { back: a };
    a.g = { get x() { return b; } };
    return a;
  });
  cycle("closed in a getter's object:", () => {
    const a = { list: [{ get self() { return a; } }] };
    return a;
  });
  cycle("closed below a getter:", () => {
    const inner = { k: [] };
    inner.k.push(inner);
    return { get x() { return inner; } };
  });
  cycle("through a proxy:", () => {
    const a = { name: "a" };
    a.p = new Proxy({ inner: [a] }, {});
    return a;
  });
  cycle("an array in itself:", () => {
    const arr = [1, 2];
    arr.push([arr]);
    return arr;
  });
  cycle("an error's constructor:", () => {
    const e = new TypeError("t");
    e.self = { e };
    return { e };
  });
  cycle("a key that is empty:", () => {
    const a = {};
    a[""] = { x: a };
    return a;
  });
  const c = { a: {} };
  c.a.b = c;
  console.log("%j", c);
  console.log("%j", [{ a: 1 }, { b: [2] }]);
  // Deep nesting is the stack-overflow RangeError, not a crash.
  let deep = {};
  for (let i = 0; i < 200000; i++) deep = { d: deep };
  try {
    JSON.stringify(deep);
    print("deep: no error");
  } catch (e) {
    print("deep:", e.name);
  }
  let deepArr = [];
  for (let i = 0; i < 200000; i++) deepArr = [deepArr];
  try {
    JSON.stringify(deepArr);
    print("deep array: no error");
  } catch (e) {
    print("deep array:", e.name);
  }
}

// --- Objects in parse: the same names again and again, and what breaks the pattern.
{
  const t = '[{"a":1,"b":2},{"a":3,"b":4},{"b":5,"a":6},{"a":7},{"a":8,"b":9,"c":10},{"a":11,"b":12},' +
    '{"a":1,"a":2,"b":3},{"a":1,"b":2,"a":3},{"1":"x","a":1,"0":"y"},{"a":1,"b":2},{},{"":0,"a":1},' +
    '{"__proto__":{"x":1},"a":2},{"a":{"a":{"a":1,"b":2},"b":[{"a":1,"b":2}]},"b":3},{"\\u0061":1,"b":2},' +
    '{"a\\n":1,"b":2},{"\u4e2d":1,"a":2},{"\u4e2d":3,"a":4},{"length":1,"constructor":2,"toString":3}]';
  const v = JSON.parse(t);
  for (const o of v) print(JSON.stringify(o), Object.keys(o).join("|"), Object.getPrototypeOf(o) === Object.prototype);
  print(same(JSON.stringify(v), JSON.stringify(JSON.parse(t, (k, x) => x))));
  print(v[12].__proto__.x, Object.getOwnPropertyNames(v[12]).join(), typeof v[18].toString);
  // Objects of one layout are independent objects.
  v[0].a = "changed";
  v[0].z = 1;
  delete v[1].a;
  print(JSON.stringify(v.slice(0, 2)), JSON.stringify(v[5]), JSON.stringify(v[9]));
  const rows = JSON.parse("[" + Array.from({ length: 300 }, (_, i) => `{"id":${i},"name":"n${i}","tags":["a","b"],"owner":{"id":${i % 7},"ok":${i % 2 === 0}},"note":null}`).join(",") + "]");
  print(rows.length, JSON.stringify(rows[299]), rows.every((r, i) => r.id === i && r.owner.id === i % 7 && Object.keys(r).join() === "id,name,tags,owner,note"));
  const wide = JSON.parse('[{"a":1,"\u4e2d":"\u6587"},{"a":2,"\u4e2d":"\u6587"}]');
  print(JSON.stringify(wide), Object.keys(wide[1]).join());
  const big = {};
  for (let i = 0; i < 200; i++) big["k" + i] = i;
  const twice = JSON.parse(`[${JSON.stringify(big)},${JSON.stringify(big)}]`);
  print(Object.keys(twice[1]).length, twice[1].k199, same(JSON.stringify(twice[0]), JSON.stringify(big)));
}
for (const t of ['{"a":1,}', '{"a" 1}', '{a:1}', '[{"a":1},{"a":1,]', '{"a":1,"b"}', '[{"a":1},{"a"', '{"a":1 "b":2}', "[1,]", '["a\tb"]', '"\\x"', '"\\u12g4"', '"abc']) {
  try {
    print(JSON.stringify(JSON.parse(t)));
  } catch (e) {
    print(e.name + ":", e.message);
  }
}

// --- Objects in parse, made with the shape the object before them got: what the program does with
// them afterwards, and the names that look like the expected ones but are not.
{
  const generic = (t) => JSON.stringify(JSON.parse(t, (k, x) => x));
  const show = (t) => {
    let v;
    try {
      v = JSON.parse(t);
    } catch (e) {
      print(e.name + ":", e.message, same(e.message, (() => { try { JSON.parse(t, (k, x) => x); } catch (g) { return g.message; } })()));
      return;
    }
    const keys = (o) => (o && typeof o === "object" ? (Array.isArray(o) ? o.map(keys).join(" ") : "{" + Object.keys(o).join(",") + "}") : "");
    print(JSON.stringify(v), keys(v), same(JSON.stringify(v), generic(t)));
  };
  for (const t of [
    '[{"ab":1},{"a":2},{"abc":3},{"ab":4},{"a":5,"ab":6},{"ab":7,"a":8}]',
    '[{"a":1},{"a\\"":2},{"a\\\\":3},{"a\\\\":4},{"a":5}]',
    '[{"a":1},{"\\u0061":2},{"a":3},{"\\u0061":4,"b":5},{"a":6,"b":7}]',
    '[{"a":1,"b":2},{"a":1,"a":2},{"a":3,"b":4},{"a":5,"b":6,"a":7},{"b":8,"a":9}]',
    '[{"1":1,"0":2},{"1":3,"0":4},{"0":5,"1":6},{"01":7,"1":8},{"-1":9,"1":0}]',
    '[{"__proto__":1},{"__proto__":2},{"__proto__":{"p":3},"q":4}]',
    '[{"":0},{"":1,"a":2},{"a":3,"":4}]',
    '[{"a" : 1 , "b":2}, { "a":1,"b" :2 },{"a":1,\n"b":2}\n,\t{"a":1,"b":2}]',
    '[[{"a":1}],[{"a":2,"b":3}],[{"b":1,"a":2}],[[{"a":4}]],{"a":{"a":{"a":5}}}]',
    '[{"x":{"p":1,"q":2},"y":[{"p":3,"q":4}]},{"x":{"q":5,"p":6},"y":[{"p":7}]},{"x":{"p":8,"q":9},"y":[]}]',
    '{"a":{"b":1},"c":{"b":2},"d":[{"b":3},{"e":4}]}',
    '[{"\u00e9":1,"\u00ff":2},{"\u00e9":3,"\u00ff":4},{"\u00ff":5}]',
    '["\u4e2d",{"a":1,"\u6587":2},{"a":3,"\u6587":4},{"\u6587":5,"a":6}]',
    '[{"a":1,"b":2},{"a":1,"b":2,',
    '[{"a":1,"b":2},{"a":1,"b"',
    '[{"a":1,"b":2},{"a":1,"b":}',
    '[{"a":1,"b":2},{"a":1 "b":2}]',
    '[{"a":1,"b":2},{"a":1,"b":2,"c"}]',
    '[{"a":1,"b":2},{"a":1,"b',
    '[{"a":1,"b":2},{"a":1,"b":2}',
    '[{"ab":1},{"a',
    '[{"a\\u00":1}]',
    '[{"a":1},{"a\\u0":1}]',
  ]) show(t);
  // Objects of a shape their names were predicted for are independent, ordinary objects: changed,
  // deleted from, frozen, made prototypes, given other prototypes.
  const t = "[" + Array.from({ length: 50 }, (_, i) => `{"id":${i},"name":"n${i}","ok":${i % 2 === 0}}`).join(",") + "]";
  const a = JSON.parse(t);
  const b = JSON.parse(t);
  print(a !== b, a[0] !== b[0], same(JSON.stringify(a), JSON.stringify(b)), Object.keys(a[49]).join(), a[49].hasOwnProperty("ok"), "x" in a[49]);
  a[0].extra = 1;
  delete a[1].name;
  a[2].name = "renamed";
  Object.freeze(a[3]);
  try {
    a[3].id = 99;
  } catch (e) {
    print(e.name);
  }
  const child = Object.create(a[4]);
  child.own = 1;
  Object.setPrototypeOf(a[5], { inherited: "yes" });
  a[6].__proto__ = { viaSetter: true };
  print(JSON.stringify(a.slice(0, 7)), a[3].id, Object.isFrozen(a[3]), child.name, child.own, a[5].inherited, a[6].viaSetter, Object.keys(a[6]).join());
  print(JSON.stringify(b.slice(0, 7)), Object.isFrozen(b[3]), Object.getPrototypeOf(b[5]) === Object.prototype);
  // Parsed again after the first results were changed: the same objects as the first time.
  const c = JSON.parse(t);
  print(same(JSON.stringify(c), JSON.stringify(b)), Object.keys(c[0]).join(), Object.keys(c[1]).join(), Object.isFrozen(c[3]));
  // A property read in a loop over rows of one shape, then rows of others, then literals of the
  // same names.
  const sum = (rows) => {
    let s = 0;
    for (const r of rows) s += r.id + (r.name ? r.name.length : 0) + (r.ok ? 1 : 0);
    return s;
  };
  const other = JSON.parse("[" + Array.from({ length: 50 }, (_, i) => `{"name":"m${i}","id":${i}}`).join(",") + "]");
  const mixed = JSON.parse('[{"id":1},{"id":2,"name":"x"},{"ok":true,"id":3},{"id":4,"name":"yy","ok":false,"more":1}]');
  const literals = Array.from({ length: 50 }, (_, i) => ({ id: i, name: "n" + i, ok: i % 2 === 0 }));
  print(sum(c), sum(other), sum(mixed), sum(literals), sum(c), sum(a));
  // Many members: an object literal's most inline (60), past it, and past a dictionary's limit.
  for (const n of [59, 60, 61, 64, 65, 66]) {
    const o = {};
    for (let i = 0; i < n; i++) o["m" + ((i * 7) % n)] = i;
    const text = JSON.stringify(o);
    const two = JSON.parse(`[${text},${text}]`);
    two[1]["m0"] = "changed";
    two[1].added = true;
    delete two[0]["m1"];
    print(n, Object.keys(two[0]).length, Object.keys(two[1]).length, two[1]["m" + (n - 1)], same(JSON.stringify(JSON.parse(text)), generic(text)), JSON.stringify(two[1]).length);
  }
  // A repeated name among many.
  const rep = "{" + Array.from({ length: 70 }, (_, i) => `"k${i % 40}":${i}`).join(",") + "}";
  print(JSON.stringify(JSON.parse(rep)) === generic(rep), Object.keys(JSON.parse(rep)).length, JSON.parse(rep).k5);
  // The records the reviver sees are of the objects as parsed, also when they repeat a layout.
  const seen = [];
  JSON.parse('[{"a":1,"b":[2]},{"a":3,"b":[4]},{"b":[5],"a":6}]', function (k, v) {
    seen.push(k + "=" + JSON.stringify(v));
    return v;
  });
  print(seen.join(" "));
}

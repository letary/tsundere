// `map.get(k)`, `map.has(k)` and `set.has(v)` read the table where the call site's callee is the
// realm's method and the receiver a real map or set (interp/collections.rs). Each site below runs
// several times, so that it is quickened (`CallH`) before the case that matters. Keys of every
// kind, SameValueZero; a method replaced, and put back, at a site that already took the fast
// path; a receiver that is no map (the builtin's TypeError); subclasses with and without their
// own method; a string's hash kept in its cell across a property key and an append.
const get = (m, k) => m.get(k);
const has = (m, k) => m.has(k);
const sHas = (s, v) => s.has(v);
const show = (v) => (typeof v === "symbol" ? v.toString() : typeof v === "bigint" ? v + "n" : String(v));

const obj = {};
const sym = Symbol("s");
const fn = () => 1;
const wide = "€éx";
const m = new Map([
  [1, "one"],
  [2.5, "two and a half"],
  [NaN, "nan"],
  [0, "zero"],
  ["", "empty"],
  ["a", "a"],
  ["position.velocity.x0", "long"],
  [wide, "wide"],
  [obj, "obj"],
  [sym, "sym"],
  [fn, "fn"],
  [true, "true"],
  [null, "null"],
  [undefined, "undefined"],
  [10n, "bigint"],
]);
for (let r = 0; r < 3; r++) {
  const out = [];
  for (const k of [1, 1.0, 0.5 * 2, 2.5, NaN, 0 / 0, -0, 0, "", "a", "b", "position.velocity." + "x" + 0, "€" + "éx", obj, {}, sym, Symbol("s"), fn, true, false, null, undefined, 10n, 5n * 2n, "1", 2]) {
    out.push(show(get(m, k)) + "/" + has(m, k));
  }
  print(r, out.join(" "));
}
// A missing argument is undefined.
print(m.get(), m.has(), new Map().get(), new Map([[undefined, 7]]).get(), new Set([undefined]).has());

const s = new Set([1, "x", NaN, -0, obj, "position.velocity.y0"]);
for (let r = 0; r < 3; r++) {
  const out = [];
  for (const v of [1, 1.0, "x", "y", NaN, 0, -0, obj, {}, "position.velocity." + "y0", "position.velocity.y1"]) out.push(sHas(s, v));
  print("set", r, out.join(" "));
}

// The method replaced at a quickened site, then put back; `has` of both, and `set.has`.
const orig = { get: Map.prototype.get, has: Map.prototype.has, sHas: Set.prototype.has };
const before = [get(m, 1), has(m, 1), sHas(s, 1)];
Map.prototype.get = function (k) {
  return "replaced get " + show(k) + " " + (this === m);
};
Map.prototype.has = function (k) {
  return "replaced has " + show(k);
};
Set.prototype.has = function (v) {
  return "replaced set.has " + show(v);
};
const during = [get(m, 1), has(m, 2), sHas(s, "x")];
Map.prototype.get = orig.get;
Map.prototype.has = orig.has;
Set.prototype.has = orig.sHas;
print(before.join(), "|", during.join(), "|", [get(m, 1), has(m, 2), sHas(s, "x")].join());
// An own `get` on one map shadows the prototype's at the same site.
const own = new Map([[1, "own map"]]);
own.get = (k) => "own property " + k;
print(get(own, 1), get(m, 1), get(new Map([[1, "plain"]]), 1));

// A receiver that is no map: the builtin's TypeError, from a call site the method was quickened at
// and from `call`.
const tryIt = (f) => {
  try {
    return show(f());
  } catch (e) {
    return e.constructor.name + ": " + e.message;
  }
};
const borrowed = { get: Map.prototype.get, has: Map.prototype.has };
for (let r = 0; r < 3; r++) get(m, 1);
print(tryIt(() => get(borrowed, 1)));
print(tryIt(() => has(borrowed, 1)));
print(tryIt(() => Map.prototype.get.call({}, 1)));
print(tryIt(() => Map.prototype.get.call(new Set([1]), 1)));
print(tryIt(() => Map.prototype.has.call(new WeakMap(), {})));
print(tryIt(() => Set.prototype.has.call(new Map([[1, 1]]), 1)));
print(tryIt(() => Map.prototype.get.call(1, 1)));
print(tryIt(() => Map.prototype.get.call("str", 1)));
print(tryIt(() => Map.prototype.get.call(undefined, 1)));
const loose = m.get;
print(tryIt(() => loose(1)));
// A map whose prototype is no longer Map.prototype is still a map to the builtin.
const orphan = new Map([[1, "orphan"]]);
Object.setPrototypeOf(orphan, { get: Map.prototype.get });
print(get(orphan, 1), Map.prototype.has.call(orphan, 1));

// Subclasses: one that overrides `get` and `has`, one that does not (its instances are maps).
let calls = 0;
class Counting extends Map {
  get(k) {
    calls++;
    return "counted " + super.get(k);
  }
  has(k) {
    calls++;
    return !super.has(k);
  }
}
class Plain extends Map {}
class PlainSet extends Set {
  has(v) {
    calls++;
    return super.has(v) ? "yes" : "no";
  }
}
const c = new Counting([[1, "c"]]);
const p = new Plain([[1, "p"]]);
const ps = new PlainSet([1]);
const sub = [];
for (let r = 0; r < 3; r++) sub.push(get(c, 1), has(c, 1), get(p, 1), has(p, 2), sHas(ps, 1), sHas(ps, 2));
print(sub.join(), calls);

// A string key's hash is kept in its cell: the same string then used as a property key (it gets an
// atom), compared with other cells of its content, and grown by `+=` (other units, so another
// hash) must still find what equal content finds.
const dyn = "dyn" + 1;
const km = new Map([[dyn, "by dyn"]]);
const o = {};
o[dyn] = "as property";
print(get(km, dyn), get(km, "dyn1"), get(km, "dyn" + "1"), o[dyn], o.dyn1, dyn === "dyn1", "dyn1" === dyn);
const keys = Object.keys({ alpha: 1, beta: 2 });
const am = new Map([["alpha", 1], [keys[1], 2]]);
print(get(am, keys[0]), get(am, "beta"), get(am, "be" + "ta"), has(am, keys[0] + ""));
const prefixes = new Set(["a", "ab", "abcd", "abcdefgh", "abcdefghijklmnop"]);
let grown = "";
const hits = [];
for (let i = 0; i < 20; i++) {
  hits.push(sHas(prefixes, grown) ? grown.length : "-");
  grown += String.fromCharCode(97 + i);
}
print(hits.join(" "));
let built = "q";
const bm = new Map();
for (let i = 0; i < 10; i++) {
  bm.set(built, i);
  built += i;
}
print(get(bm, "q"), get(bm, "q0"), get(bm, "q012"), get(bm, built), bm.size, [...bm.keys()].join());
// Strings equal by content and kept hashes, through `===` and `includes`.
const x1 = "pos" + "ition";
const x2 = ["p", "o", "s", "i", "t", "i", "o", "n"].join("");
new Set([x1]).has(x2);
new Map([[x2, 0]]).has(x1);
print(x1 === x2, [x1].includes(x2), x1 === x2 + "", "position" === x1, x2.length);

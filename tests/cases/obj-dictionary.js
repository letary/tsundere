// Objects with many properties (a dictionary shape past 64): the same sites before and after
// the change, deletes and their holes, enumeration order, accessors, an object like that as a
// prototype, as a class instance, as a function, and many of them made and dropped while other
// sites stay cached.

function get(o, k) {
  return o[k];
}
function getA(o) {
  return o.a;
}
function setA(o, v) {
  o.a = v;
}
function addZ(o, v) {
  o.z = v;
}

// One object across the limit, read and written at sites that cached it while it was small.
const t = { a: 1 };
let log = [];
for (let i = 0; i < 200; i++) {
  setA(t, i);
  t["k" + i] = i;
  if (i % 40 === 0) log.push(getA(t) + ":" + Object.keys(t).length);
}
print(log.join(" "), get(t, "k0"), get(t, "k199"), get(t, "nope"));
addZ(t, "z");
print(t.z, getA({ a: "small" }), Object.keys(t).length);

// Deletes: holes, the squeeze, re-adds; the order of what is left.
for (let i = 0; i < 200; i += 2) delete t["k" + i];
print(Object.keys(t).length, Object.keys(t).slice(0, 5).join(","), t.k1, t.k2, "k2" in t, "k3" in t);
for (let i = 3; i < 200; i += 4) delete t["k" + i];
t.k0 = "back";
t.fresh = 1;
const ks = Object.keys(t);
print(ks.length, ks.slice(0, 4).join(","), ks.slice(-3).join(","), t.k0, t.k3, t.k5);
let n = 0;
for (const k in t) n += k.length;
print(n, JSON.stringify(t).length);
for (const k of Object.keys(t)) delete t[k];
print(Object.keys(t).length, JSON.stringify(t), getA(t));
t.again = 1;
print(JSON.stringify(t));

// Integer-like keys among the names, across the limit and after deletes.
const mixed = {};
for (let i = 0; i < 80; i++) {
  mixed["n" + i] = i;
  mixed[100 - i] = -i;
}
delete mixed[90];
delete mixed.n3;
const mk = Object.keys(mixed);
print(mk.length, mk.slice(0, 4).join(","), mk.slice(78, 83).join(","), mk.slice(-2).join(","));
const copy = { ...mixed, extra: 1 };
print(Object.keys(copy).length, copy[21], copy.n79, JSON.stringify(mixed).slice(0, 40));

// Accessors on an object that becomes a dictionary, and one defined on it after.
const acc = {
  _v: 1,
  get v() {
    return this._v;
  },
  set v(x) {
    this._v = x * 2;
  },
};
for (let i = 0; i < 100; i++) acc["p" + i] = i;
acc.v = 21;
print(acc.v, acc._v, Object.keys(acc).length, Object.keys(acc).includes("v"));
delete acc.v;
acc.v = 5;
print(acc.v, acc._v);

// A dictionary object as a prototype: reads through it are cached, then it changes.
function Proto() {}
const shared = {};
for (let i = 0; i < 100; i++) shared["m" + i] = () => "m" + i;
shared.tag = "first";
Proto.prototype = shared;
const inst = new Proto();
function tag(o) {
  return o.tag;
}
function m50(o) {
  return o.m50();
}
for (let i = 0; i < 3; i++) log = [tag(inst), m50(inst)];
print(log.join(" "));
shared.tag = "second";
print(tag(inst));
delete shared.tag;
print(tag(inst));
shared.tag = "third";
shared.m50 = () => "replaced";
print(tag(inst), m50(inst));
for (let i = 0; i < 100; i += 1) if (i !== 50) delete shared["m" + i];
print(tag(inst), m50(inst), Object.keys(shared).join(","));
inst.tag = "own";
print(tag(inst), tag(new Proto()));

// A class instance that grows into a table, next to its small siblings at the same sites.
class Bag {
  constructor(id) {
    this.id = id;
  }
  get size() {
    return Object.keys(this).length;
  }
  put(k, v) {
    this[k] = v;
    return this;
  }
}
const big = new Bag(1);
const small = new Bag(2);
function idOf(b) {
  return b.id;
}
for (let i = 0; i < 90; i++) {
  big.put("x" + i, i);
  log = idOf(big) + idOf(small);
}
print(log, big.size, small.size, big.x89, small.put("y", 1).y, big instanceof Bag);

// A function with many properties, then `new` of it and its own `prototype`.
function Many() {
  this.made = true;
}
for (let i = 0; i < 80; i++) Many["s" + i] = i;
Many.prototype.hello = () => "hello";
const many = new Many();
print(many.made, many.hello(), Many.s79, Object.keys(Many).length, new Many() instanceof Many);
delete Many.s0;
print(Object.keys(Many).length, new Many().hello());

// Many tables made and dropped while a site reads small objects of one shape: a table's shape
// freed and its address reused must not answer for anything.
function px(o) {
  return o.px;
}
let total = 0;
for (let round = 0; round < 300; round++) {
  const d = { px: round };
  for (let i = 0; i < 70; i++) d["f" + ((i * 7 + round) % 97)] = i;
  total += px(d) + px({ px: 1 }) + px({ q: 0, px: 2 });
  if (round % 3 === 0) delete d.px;
  total += px(d) === undefined ? 1000 : 0;
}
print(total);

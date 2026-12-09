// Sites of several shapes (interp/poly.rs): the first two shapes whose answer is an own inline
// data slot are kept in the site's own words ("Inline entries"), the others asked of the shared
// cache. Each site here first takes another cached form, whose words then mean something else
// (an own getter's slot in C, a slot up the chain's address, an add's new shape, `length`), then
// meets data of several shapes, then the first kind of receiver again, and every answer is what
// a lookup gives.

// Reads: 2 shapes, then 3, then 5 (the table), then the first again.
function readV(os) {
  let out = [];
  for (let k = 0; k < 3; k++) for (const o of os) out.push(o.v);
  return out.join();
}
const a = { v: 1 };
const b = { w: 0, v: 2 };
const c = { w: 0, u: 0, v: 3 };
const d = Object.create({ v: 4 });
const e = { get v() { return 5; } };
print(readV([a, b]), readV([a, b, c]), readV([c, d, e, a, b]));

// An own getter first (its slot in C), then data of two shapes, then the getter object again.
function readG(os) {
  let out = [];
  for (let k = 0; k < 2; k++) for (const o of os) out.push(o.g);
  return out.join();
}
let calls = 0;
const getterObj = { pad: 0, get g() { calls++; return "getter"; } };
print(readG([getterObj]), readG([{ g: "x" }, { q: 0, g: "y" }, getterObj]), calls);

// A slot up the chain first (its address in the words of a second entry), then own data.
class Base {
  m() {
    return "proto";
  }
}
function readM(os) {
  let out = [];
  for (let k = 0; k < 2; k++) for (const o of os) out.push(typeof o.m === "function" ? o.m() : o.m);
  return out.join();
}
print(readM([new Base()]), readM([{ m: "own1" }, { z: 0, m: "own2" }, new Base()]));

// `length` first (arrays, strings), then objects with a `length` of their own.
function readLen(os) {
  let out = [];
  for (const o of os) out.push(o.length);
  return out.join();
}
print(readLen([[1, 2], "abc"]), readLen([{ length: 7 }, { k: 0, length: 8 }, [1], "xy"]));

// The property deleted, the object reshaped, values changed between reads.
const p = { v: 10 };
const q = { w: 0, v: 20 };
const seen = [];
for (let k = 0; k < 6; k++) {
  for (const o of [p, q]) seen.push(o.v);
  if (k === 1) p.v = 11;
  if (k === 2) delete q.v;
  if (k === 3) q.v = 21;
}
print(seen.join());

// Writes: 2 shapes, then a frozen one (strict TypeError), a sealed one, one whose name is a setter
// up the chain, one that has no such property yet (an add), a dictionary.
class WithSetter {
  set v(x) {
    this.log = "set " + x;
  }
}
const dict = {};
for (let i = 0; i < 70; i++) dict["k" + i] = i;
dict.v = 0;
const frozen = Object.freeze({ v: 0 });
const sealed = Object.seal({ w: 0, v: 0 });
const targets = [{ v: 0 }, { w: 0, v: 0 }, frozen, sealed, new WithSetter(), {}, dict];
function writeV(os, x) {
  for (const o of os) {
    try {
      o.v = x;
    } catch (err) {
      print(err.constructor.name, err.message);
    }
  }
}
for (let k = 0; k < 3; k++) writeV(targets, k + 1);
print(targets.map((o) => o.v + (o.log ? "/" + o.log : "")).join());

// An add first (the new shape in the site's words), then own writes of two shapes.
function addThenWrite(os, x) {
  for (const o of os) o.n = x;
}
const fresh = [{}, {}];
addThenWrite(fresh, 1);
const owners = [{ n: 0 }, { m: 0, n: 0 }];
for (let k = 0; k < 3; k++) addThenWrite([...owners, {}], k + 10);
print(fresh.map((o) => o.n).join(), owners.map((o) => o.n).join());

// The same pair through a setter whose store sees several shapes (`plain_setter` with a poly
// store) and a getter whose read does (`plain_getter`).
class P {
  constructor(x) {
    this._x = x;
  }
  get x() {
    return this._x;
  }
  set x(v) {
    this._x = v;
  }
}
class Q extends P {
  constructor(x) {
    super(x);
    this.q = 1;
  }
}
class R extends P {
  constructor(x) {
    super(x);
    this.r = 1;
    this.s = 2;
  }
}
const ps = [new P(1), new Q(2), new R(3), new P(4)];
let acc = 0;
for (let k = 0; k < 4; k++) {
  for (const o of ps) {
    o.x = o.x + k;
    acc += o.x;
  }
}
print(acc, ps.map((o) => o._x).join());

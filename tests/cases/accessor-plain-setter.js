// Setters a property instruction answers without a nested run or a frame (interp/accessors.rs):
// an inherited or own setter whose code is `this._x = v` is not entered when its store's cache
// answers for the receiver with a writable data slot (`plain_setter`), and is entered as before
// when it does not (another shape, the field not there yet, frozen, a setter in its place, the
// setter replaced); an own setter at a site of one shape is entered as a frame (`SetPropSetter`,
// its pair read from the receiver's slot), and every receiver of the shape has its own.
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
function writeX(ps, base) {
  for (let k = 0; k < 4; k++) for (let j = 0; j < ps.length; j++) ps[j].x = base + k * 10 + j;
  return ps.map((p) => p._x).join();
}
print(writeX([new P(1), new P(2)], 100), writeX([new P(1), new Q(2), new P(3)], 200));

// The value an object: counted once per store, the old one released.
const holder = new P(0);
let last;
for (let k = 0; k < 5; k++) {
  last = { k };
  holder.x = last;
}
print(holder.x === last, holder.x.k);

// The setter replaced on the prototype mid-loop, then again by one that is no plain store.
const r = new P(1);
const seen = [];
for (let k = 0; k < 6; k++) {
  r.x = k;
  seen.push(r._x);
  if (k === 1) Object.defineProperty(P.prototype, "x", { set(v) { this._x = v * 100; }, get() { return this._x; }, configurable: true });
  if (k === 3) Object.defineProperty(P.prototype, "x", { set(v) { this._x = v; }, get() { return this._x; }, configurable: true });
}
print(seen.join());

// The backing field not there yet: the setter's store is an add, and the setter runs.
class A {
  set v(x) {
    this._v = x;
  }
}
const adds = [];
for (let k = 0; k < 4; k++) {
  const a = new A();
  a.v = k;
  a.v = k + 1;
  adds.push(a._v, Object.keys(a).join());
}
print(adds.join());

// Frozen and sealed receivers: a frozen one's store throws (strict mode), a sealed one's is made.
class F {
  constructor() {
    this._f = 0;
  }
  set f(v) {
    this._f = v;
  }
}
const fs = [new F(), new F(), new F()];
Object.seal(fs[1]);
Object.freeze(fs[2]);
for (let k = 0; k < 3; k++) {
  for (const o of fs) {
    try {
      o.f = k + 1;
    } catch (e) {
      print(e.constructor.name, e.message);
    }
  }
}
print(fs.map((o) => o._f).join());
// Frozen after the site cached the plain store.
const late = new F();
for (let k = 0; k < 4; k++) {
  try {
    late.f = k;
  } catch (e) {
    print(e.constructor.name, e.message);
  }
  if (k === 1) Object.freeze(late);
}
print(late._f);

// A getter only: the strict-mode TypeError, inherited and own.
class G {
  get g() {
    return 1;
  }
}
const gs = [new G(), { get g() { return 2; } }];
for (let k = 0; k < 2; k++) {
  for (const o of gs) {
    try {
      o.g = 5;
    } catch (e) {
      print(e.constructor.name, e.message);
    }
  }
}

// Receivers of several shapes, with getters, setters and data mixed, at one site.
const mixed = [new P(1), new Q(2), { x: 3 }, { _x: 4, set x(v) { this._x = -v; }, get x() { return this._x; } }, Object.create(P.prototype)];
for (let k = 0; k < 3; k++) for (let j = 0; j < mixed.length; j++) mixed[j].x = k * 10 + j;
print(mixed.map((o) => o.x + "/" + o._x).join());

// Own setters (`Object.defineProperty`, a literal's): one function shared, one per object.
function ownSet(v) {
  this._x = v;
}
const owns = [];
for (let i = 0; i < 4; i++) {
  const o = { _x: 0 };
  Object.defineProperty(o, "x", { set: ownSet, configurable: true });
  owns.push(o);
}
for (let k = 0; k < 3; k++) for (const o of owns) o.x = k;
print(owns.map((o) => o._x).join());
const lits = [];
for (let i = 0; i < 4; i++) lits.push({ _y: 0, set y(v) { this._y = v + i; } });
for (let k = 0; k < 3; k++) for (const o of lits) o.y = k * 10;
print(lits.map((o) => o._y).join());
// An own setter redefined on the same object, then deleted (the write adds a data property).
const d = { _z: 0 };
Object.defineProperty(d, "z", { set: ownSet, configurable: true });
const dz = [];
for (let k = 0; k < 6; k++) {
  d.z = k;
  dz.push(d._z, d.z);
  if (k === 1) Object.defineProperty(d, "z", { set(v) { this._z = v * 2; }, configurable: true });
  if (k === 3) delete d.z;
}
print(dz.join());

// Setters that are no plain store: a rest parameter, two parameters, a value returned, a store
// into another object, a setter that throws, a store that meets another setter.
const odd = { _a: 0 };
Object.defineProperty(odd, "rest", {
  set: function (...v) {
    this._a = v;
  },
});
Object.defineProperty(odd, "two", {
  set: function (a, b) {
    this._a = a;
  },
});
Object.defineProperty(odd, "ret", {
  set(v) {
    this._a = v;
    return 7;
  },
});
const other = { _a: 0 };
Object.defineProperty(odd, "away", {
  set(v) {
    other._a = v;
  },
});
for (let k = 0; k < 2; k++) {
  odd.rest = k;
  const q = Array.isArray(odd._a) + ":" + odd._a.length + ":" + odd._a[0];
  odd.two = k + 1;
  const t = odd._a;
  odd.ret = k + 2;
  const u = odd._a;
  odd.away = k + 3;
  print(q, t, u, other._a, odd._a);
}
class Thrower {
  set t(v) {
    throw new Error("no " + v);
  }
}
for (let k = 0; k < 2; k++) {
  try {
    new Thrower().t = k;
  } catch (e) {
    print(e.message);
  }
}
class Chain {
  set _c(v) {
    this.log.push("inner " + v);
  }
  set c(v) {
    this._c = v;
  }
}
const ch = new Chain();
ch.log = [];
for (let k = 0; k < 3; k++) ch.c = k;
print(ch.log.join());

// The result of an assignment through a setter is the value assigned.
const pv = new P(0);
let res;
for (let k = 0; k < 3; k++) res = pv.x = k + 0.5;
print(res, pv._x);

// A recursion through an own setter.
const rec = {
  n: 0,
  set deep(v) {
    if (v > 0) {
      this.n++;
      this.deep = v - 1;
    }
  },
};
rec.deep = 300;
print(rec.n);

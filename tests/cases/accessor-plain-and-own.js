// Getters a property instruction answers without a nested run (interp/accessors.rs): an
// inherited getter whose code is `return this._x` is not entered when its read's cache answers
// for the receiver (`plain_getter`), and is entered as before when it does not (another shape,
// the field gone, on the prototype, the getter replaced); an own getter at a site of one shape is
// entered as a frame (`GetPropGetter`, its pair read from the receiver's slot), and every
// receiver of the shape has its own.
class P {
  constructor(x) {
    this._x = x;
  }
  get x() {
    return this._x;
  }
  get boxed() {
    return this._o;
  }
}
class Q extends P {
  constructor(x) {
    super(x);
    this.q = 1;
  }
}
function readX(ps) {
  let s = 0;
  for (let k = 0; k < 4; k++) for (const p of ps) s += p.x;
  return s;
}
print(readX([new P(1), new P(2)]), readX([new P(1), new Q(2), new P(3)]));

// The backing field deleted, moved to the prototype, re-added: the getter reads what it reads.
const o = new P(5);
const seen = [];
for (let k = 0; k < 6; k++) {
  seen.push(o.x);
  if (k === 1) delete o._x;
  if (k === 3) o._x = 7;
}
P.prototype._x = "proto";
seen.push(new P(9).x, Object.create(P.prototype).x);
print(seen.join());

// The getter's value is an object: counted once per read.
const holder = new P(0);
holder._o = { v: 1 };
let objs = 0;
for (let k = 0; k < 5; k++) objs += holder.boxed.v;
print(objs);

// The getter replaced on the prototype, then the class's method changed again.
let r = [];
const p = new P(1);
for (let k = 0; k < 4; k++) {
  r.push(p.x);
  if (k === 1) Object.defineProperty(P.prototype, "x", { get() { return this._x * 100; }, configurable: true });
}
print(r.join());

// A getter that is no plain read: entered.
class C {
  constructor() {
    this.n = 2;
  }
  get twice() {
    return this.n * 2;
  }
}
let t = 0;
for (let k = 0; k < 3; k++) t += new C().twice;
print(t);

// Own getters: per-object closures on objects of one shape.
let own = 0;
for (let i = 0; i < 5; i++) {
  const v = { get value() { return i * 3; } };
  own += v.value;
}
print(own);

// A live view (Object.defineProperty on a plain object), read and written.
function view(store) {
  const out = {};
  for (const key of Object.keys(store)) {
    Object.defineProperty(out, key, {
      enumerable: true,
      get: () => store[key],
      set: (v) => {
        store[key] = v;
      },
    });
  }
  return out;
}
const views = [view({ a: 1, b: 2 }), view({ a: 10, b: 20 })];
let vs = 0;
for (let k = 0; k < 3; k++) {
  for (const v of views) {
    vs += v.a + v.b;
    v.a += 1;
  }
}
print(vs);

// A static getter, inherited by a subclass (the same site sees both: two shapes).
class S {
  static get who() {
    return this.name;
  }
}
class T extends S {}
const who = [];
for (let k = 0; k < 2; k++) for (const c of [S, T]) who.push(c.who);
print(who.join());

// An own getter redefined on the same object, and one that throws.
const d = {};
Object.defineProperty(d, "g", { get() { return 1; }, configurable: true });
let dg = 0;
for (let k = 0; k < 4; k++) {
  dg += d.g;
  if (k === 1) Object.defineProperty(d, "g", { get() { return 100; }, configurable: true });
}
print(dg);
const thrower = {
  y: 7,
  get x() {
    throw new Error("boom " + this.y);
  },
};
for (let k = 0; k < 2; k++) {
  try {
    thrower.x;
  } catch (e) {
    print(e.message);
  }
}

// An own getter that is no JS function's: a bound function, called as before.
const b = {};
Object.defineProperty(b, "h", { get: function () { return this === b; }.bind(b) });
let bh = 0;
for (let k = 0; k < 3; k++) bh += b.h ? 1 : 0;
print(bh);

// A recursion through an own getter.
const rec = {
  n: 0,
  get deep() {
    return this.n >= 200 ? this.n : (this.n++, this.deep);
  },
};
print(rec.deep);

// Inline caches against objects closed, redefined or given another prototype after a site was
// cached on them: each site runs in a loop first (it caches: an own write, an add, a method or a
// getter up the chain, a setter), then the object or its chain changes, then the same site runs
// again and must see the change. The same at sites that see several shapes (the shared cache).
const t = (f) => {
  try {
    return f();
  } catch (e) {
    return e.name + ": " + e.message;
  }
};

// A cached own write, then the object is frozen.
function setX(o, v) {
  o.x = v;
}
const a = { x: 0 };
for (let i = 0; i < 3; i++) setX(a, i);
Object.freeze(a);
print(t(() => setX(a, 9)), a.x);

// A sealed object's own writes are still cached and still write; its prototype changed under a
// cached own read and write, they still find the own slot.
const sealed = Object.seal({ x: 0 });
for (let i = 0; i < 3; i++) setX(sealed, i);
const own = { x: 1 };
function getX(o) {
  return o.x;
}
for (let i = 0; i < 3; i++) getX(own) + setX(own, i);
Object.setPrototypeOf(own, { x: "inherited", y: "from the new prototype" });
setX(own, 7);
print(sealed.x, getX(own), own.y, t(() => (own.y = 1)), Object.keys(own).join());

// A cached add, then an object of the shape it applies to is made non-extensible, sealed, frozen.
function addY(o) {
  o.y = 1;
  return o;
}
for (let i = 0; i < 3; i++) addY({ x: 1 });
const b = Object.preventExtensions({ x: 1 });
print(t(() => addY(b)), "y" in b);
print(t(() => addY(Object.seal({ x: 1 }))), t(() => addY(Object.freeze({ x: 1 }))));
print(addY({ x: 2 }).y);
// The same where the add has room in the object (a class's instance, an empty literal, an object
// `Object.create` made): the adds that are cached.
class Roomy {
  constructor() {
    this.x = 1;
  }
}
for (let i = 0; i < 3; i++) addY(new Roomy());
print(t(() => addY(Object.preventExtensions(new Roomy()))), t(() => addY(Object.freeze(new Roomy()))), addY(new Roomy()).y);
function addE(o) {
  o.e = 1;
  return o;
}
for (let i = 0; i < 3; i++) addE({});
print(t(() => addE(Object.preventExtensions({}))), t(() => addE(Object.seal(Object.create(null)))), addE({}).e);

// A cached add, then the prototype gets a read-only property of that name.
const proto = {};
function addZ(o) {
  o.z = 5;
  return o.z;
}
for (let i = 0; i < 3; i++) addZ(Object.create(proto));
Object.defineProperty(proto, "z", { value: 1, writable: false });
print(t(() => addZ(Object.create(proto))));
// ... or is frozen with one.
const proto2 = { w: 1 };
function addW(o) {
  o.w = 7;
  return o.w;
}
for (let i = 0; i < 3; i++) addW(Object.create(proto2));
Object.freeze(proto2);
print(t(() => addW(Object.create(proto2))), proto2.w);
// ... or gets a setter of that name further up, by a change of its own prototype.
const log = [];
const pa = {};
const pb = {
  set m(v) {
    log.push("setter " + v);
  },
};
function addM(o) {
  o.m = 1;
  return Object.keys(o).join();
}
for (let i = 0; i < 3; i++) addM(Object.create(pa));
Object.setPrototypeOf(pa, pb);
print(JSON.stringify(addM(Object.create(pa))), log.join());

// A method found up the chain, then the receiver's prototype changes.
class P1 {
  hi() {
    return "P1";
  }
}
class P2 {
  hi() {
    return "P2";
  }
}
function hi(o) {
  return o.hi();
}
const r = new P1();
for (let i = 0; i < 3; i++) hi(r);
Object.setPrototypeOf(r, P2.prototype);
print(hi(r), hi(new P1()), r instanceof P2, r instanceof P1);
// ... then the prototype of an object in the middle of the chain does.
const base1 = { name: () => "base1" };
const base2 = { name: () => "base2" };
const mid = Object.create(base1);
const leaf = Object.create(mid);
function nm(o) {
  return o.name();
}
for (let i = 0; i < 3; i++) nm(leaf);
Object.setPrototypeOf(mid, base2);
print(nm(leaf));
Object.setPrototypeOf(mid, null);
print(typeof leaf.name, Object.getPrototypeOf(mid));

// A getter found up the chain, then it is redefined as data, and back.
const gp = {
  get v() {
    return "getter";
  },
};
const go = Object.create(gp);
function rv(o) {
  return o.v;
}
for (let i = 0; i < 3; i++) rv(go);
Object.defineProperty(gp, "v", { value: "data" });
print(rv(go));
Object.defineProperty(gp, "v", {
  get() {
    return "getter2";
  },
});
print(rv(go));
// A data property up the chain made read-only: reads still see its value.
Object.defineProperty(gp, "v", { value: "ro", writable: false });
print(rv(go), t(() => (go.v = 1)));

// A setter found up the chain, then its object is frozen: the setter still runs.
const sp = {
  set s(v) {
    log.push("s" + v);
  },
};
const so = Object.create(sp);
function ws(o, v) {
  o.s = v;
}
for (let i = 0; i < 3; i++) ws(so, i);
Object.freeze(sp);
ws(so, 9);
print(log.join());

// Sites that see several shapes: own writes, then a frozen object of one of those shapes.
function setP(o, v) {
  o.p = v;
}
const objs = [{ p: 0 }, { q: 0, p: 0 }, { r: 0, s: 0, p: 0 }, { t: 0, p: 0, u: 0 }];
for (let i = 0; i < 4; i++) for (const o of objs) setP(o, i);
const frozen = Object.freeze({ r: 0, s: 0, p: 0 });
for (const o of objs) setP(o, 10);
print(t(() => setP(frozen, 11)), frozen.p, objs.map((o) => o.p).join());
// Adds at such a site, then objects of those shapes closed.
function addQ(o) {
  o.q2 = 1;
  return o.q2;
}
const makers = [() => ({}), () => ({ a: 1 }), () => new Roomy(), () => Object.create(null), () => Object.create(proto2), () => ({ b: 1 })];
for (let i = 0; i < 3; i++) for (const m of makers) addQ(m());
print(makers.map((m) => t(() => addQ(Object.preventExtensions(m())))).join(" | "));
print(makers.map((m) => addQ(m())).join());
// Reads at such a site, before and after the objects are frozen (a frozen object is read as any).
function getP(o) {
  return o.p;
}
for (let i = 0; i < 3; i++) for (const o of objs) getP(o);
for (const o of objs) Object.freeze(o);
print(objs.map(getP).join(), objs.map((o) => t(() => setP(o, 1))).join(" | "));
// Methods up the chain at such a site, then one receiver's prototype changes.
class Q1 {
  who() {
    return "Q1";
  }
}
class Q2 extends Q1 {}
class Q3 extends Q1 {
  who() {
    return "Q3";
  }
}
function who(o) {
  return o.who();
}
const qs = [new Q1(), new Q2(), new Q3()];
for (let i = 0; i < 3; i++) for (const q of qs) who(q);
Object.setPrototypeOf(qs[1], Q3.prototype);
print(qs.map(who).join());

// Objects past the dictionary limit: frozen, sealed, made non-extensible.
const dict = {};
for (let i = 0; i < 80; i++) dict["k" + i] = i;
function wk(o) {
  o.k5 = -1;
}
wk(dict);
wk(dict);
Object.freeze(dict);
print(t(() => wk(dict)), dict.k5, Object.isFrozen(dict), t(() => (dict.n = 1)), t(() => delete dict.k1));
const dict2 = {};
for (let i = 0; i < 80; i++) dict2["k" + i] = i;
Object.preventExtensions(dict2);
delete dict2.k3;
dict2.k4 = "four";
print(t(() => (dict2.k3 = 3)), dict2.k4, Object.keys(dict2).length, Object.isSealed(dict2), Object.isExtensible(dict2));
const dict3 = {};
for (let i = 0; i < 80; i++) dict3["k" + i] = i;
Object.setPrototypeOf(dict3, P2.prototype);
print(dict3.hi(), dict3 instanceof P2, dict3.k79);

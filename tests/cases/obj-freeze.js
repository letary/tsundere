// Object.freeze, seal, preventExtensions and isFrozen / isSealed / isExtensible: what each level
// refuses (an add, a delete, a redefinition, a write), on plain objects, class instances,
// functions, objects with accessors and symbols, typed arrays and primitives; a class field over
// a closed `this`; V8's messages.
const t = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name + ": " + e.message;
  }
};
// Of a function, V8's message quotes its source, which the engine does not keep: the name only.
const tn = (f) => {
  try {
    return String(f());
  } catch (e) {
    return e.name;
  }
};
const levels = (o) => [Object.isExtensible(o), Object.isSealed(o), Object.isFrozen(o)].join("/");

// Each level on a plain object.
const p = Object.preventExtensions({ a: 1 });
print(levels(p), t(() => (p.b = 2)), t(() => (p.a = 3)), t(() => delete p.a), "a" in p, t(() => Object.defineProperty(p, "c", { value: 1 })));
const s = Object.seal({ a: 1, b: 2 });
print(levels(s), t(() => (s.c = 2)), t(() => (s.a = 3)), t(() => delete s.a), s.a, t(() => Object.defineProperty(s, "b", { enumerable: false })));
print(t(() => Object.defineProperty(s, "b", { writable: false })), Object.isFrozen(s), t(() => Object.defineProperty(s, "a", { writable: false })), Object.isFrozen(s));
const f = Object.freeze({ a: 1, nested: { b: 2 } });
print(levels(f), t(() => (f.a = 2)), t(() => (f.z = 2)), t(() => delete f.a), t(() => Object.defineProperty(f, "a", { value: 1 })));
f.nested.b = 3;
print(f.nested.b, Object.isFrozen(f.nested), JSON.stringify(f), Object.keys(f).join());
// Each returns its argument; a primitive is returned as it is and counts as closed.
const same = {};
print(Object.freeze(same) === same, Object.seal(same) === same, Object.preventExtensions(same) === same);
print(Object.freeze(1), Object.seal("s"), Object.preventExtensions(true), Object.freeze(undefined), Object.freeze(null));
print(levels(1), levels("s"), levels(undefined), levels(Symbol("q")));
// An empty object that is not extensible is sealed and frozen too.
print(levels(Object.preventExtensions({})), levels(Object.preventExtensions(Object.create(null))));
// A frozen object's accessors still run; a getter-only one is frozen as it is.
let backing = 1;
const acc = Object.freeze({
  get v() {
    return backing;
  },
  set v(x) {
    backing = x;
  },
});
acc.v = 5;
print(acc.v, levels(acc), JSON.stringify(Object.getOwnPropertyDescriptor(acc, "v").configurable));
// Symbols are frozen like names.
const sym = Symbol("k");
const fs = Object.freeze({ [sym]: 1 });
print(t(() => (fs[sym] = 2)), fs[sym], t(() => delete fs[sym]));
// Closing twice, or to a lower level, changes nothing.
const twice = Object.freeze({ x: 1 });
Object.seal(twice);
Object.preventExtensions(twice);
print(levels(twice));
// Sealed then frozen, or frozen in steps by defineProperty.
const steps = Object.seal({ x: 1, y: 2 });
Object.defineProperty(steps, "x", { writable: false });
print(levels(steps));
Object.defineProperty(steps, "y", { writable: false });
print(levels(steps));

// Class instances: the methods are the prototype's, which stays open.
class Point {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
  len() {
    return Math.hypot(this.x, this.y);
  }
}
const pt = Object.freeze(new Point(3, 4));
print(pt.len(), t(() => (pt.x = 1)), t(() => (pt.z = 1)), levels(Point.prototype));
Point.prototype.extra = () => "added later";
print(pt.extra(), pt instanceof Point);
// A frozen prototype: its names cannot be shadowed by assignment, but can be by definition.
const fp = Object.freeze({ shared: 1, method() {
  return "m";
} });
const heir = Object.create(fp);
print(t(() => (heir.shared = 2)), t(() => (heir.method = null)), heir.shared, Object.keys(heir).length);
Object.defineProperty(heir, "shared", { value: 2, writable: true, enumerable: true, configurable: true });
heir.shared = 3;
print(heir.shared, fp.shared, Object.keys(heir).join());
heir.other = 1;
print(heir.other);

// A class field over a closed `this`, or over a property the parent made non-configurable.
class Frozen {
  constructor() {
    Object.freeze(this);
  }
}
class Field extends Frozen {
  f = 1;
}
print(t(() => new Field()));
class Defines {
  constructor() {
    Object.defineProperty(this, "f", { value: "parent's", writable: true });
  }
}
class Over extends Defines {
  f = 1;
}
print(t(() => new Over()));
class Configurable {
  constructor() {
    Object.defineProperty(this, "f", { value: "parent's", configurable: true });
  }
}
class Redefines extends Configurable {
  f = "child's";
}
const rd = new Redefines();
print(rd.f, JSON.stringify(Object.getOwnPropertyDescriptor(rd, "f")));

// Functions: their `length`, `name` and `prototype` are closed with them.
function fn(a, b) {
  return a + b;
}
Object.freeze(fn);
print(levels(fn), fn(1, 2), t(() => (fn.x = 1)), tn(() => (fn.prototype = {})), tn(() => (fn.length = 5)), fn.name, fn.length);
print(JSON.stringify(Object.getOwnPropertyDescriptor(fn, "name")), JSON.stringify(Object.getOwnPropertyDescriptor(fn, "length")));
print(typeof fn.prototype, fn.prototype.constructor === fn, new fn() instanceof fn);
const arrow = Object.seal(() => 7);
print(levels(arrow), arrow(), t(() => (arrow.y = 1)), JSON.stringify(Object.getOwnPropertyNames(arrow)));
class K {
  static s = 1;
  m() {
    return "k";
  }
}
Object.freeze(K);
print(levels(K), tn(() => (K.s = 2)), t(() => (K.t = 2)), new K().m(), K.name);
const pe = Object.preventExtensions(function named() {});
print(levels(pe), pe.name, t(() => (pe.q = 1)), Object.getOwnPropertyNames(pe).join());
Object.defineProperty(pe, "name", { value: "renamed" });
print(pe.name, levels(pe));
print(levels(Math.max), levels(Object.freeze(Math.max)), Math.max(1, 2), t(() => (Math.max.x = 1)));

// Typed arrays: elements cannot be closed (V8 refuses), the object can be made non-extensible.
const ta = new Float32Array(2);
print(t(() => Object.seal(ta)), levels(ta), t(() => Object.seal(ta)), t(() => Object.freeze(ta)), levels(ta));
const ta2 = new Uint16Array(3);
ta2.named = 1;
print(t(() => Object.freeze(ta2)), levels(ta2), t(() => (ta2.named = 2)), ta2.named);
const ta3 = Object.preventExtensions(new Int8Array(2));
ta3[0] = 100;
ta3[1] = 300;
print(levels(ta3), ta3.join(), t(() => (ta3.x = 1)), levels(Object.freeze(new Uint8Array(0))));

// The builtins' own constants are frozen already.
print(t(() => (Math.PI = 3)), t(() => delete Math.PI), Math.PI, JSON.stringify(Object.getOwnPropertyDescriptor(Number, "EPSILON")));
print(JSON.stringify(Object.getOwnPropertyDescriptor(Math, "max")), Object.freeze.length, Object.isFrozen.length);

// Inherited getters and setters cached at the property instruction and entered as frames:
// results, exceptions thrown through them, recursion deeper than a nested run allows, and the
// changes that void the cache.

class Base {
  constructor(v) {
    this._v = v;
  }
  get v() {
    return this._v;
  }
  set v(x) {
    this._v = x;
  }
  get boom() {
    throw new RangeError("boom " + this._v);
  }
  set strict(x) {
    if (x < 0) throw new TypeError("negative");
    this._s = x;
  }
  get obj() {
    return { tag: this._v };
  }
}
class Mid extends Base {}
class Leaf extends Mid {
  get doubled() {
    return this.v * 2;
  }
}

function readV(o) {
  return o.v;
}
function writeV(o, x) {
  o.v = x;
}

const a = new Leaf(1);
const b = new Mid(2);
let sum = 0;
for (let i = 0; i < 6; i++) {
  writeV(a, i);
  writeV(b, i * 10);
  sum += readV(a) + readV(b) + a.doubled;
}
print(sum, a._v, b._v);

// The result of a getter is an object: it is the caller's, and nothing else holds it.
function tagOf(o) {
  return o.obj.tag;
}
print(tagOf(a), tagOf(b), tagOf(a));

// An exception out of a getter and out of a setter, caught in the caller at the access.
function tryBoom(o) {
  try {
    return o.boom;
  } catch (e) {
    return e.message;
  } finally {
    sum++;
  }
}
print(tryBoom(a), tryBoom(b), tryBoom(a), sum);
function tryStrict(o, x) {
  try {
    o.strict = x;
    return "ok " + o._s;
  } catch (e) {
    return e instanceof TypeError;
  }
}
print(tryStrict(a, 1), tryStrict(a, -1), tryStrict(a, 2), tryStrict(b, -5));

// Uncaught in the function that reads: it passes through to the caller's handler.
function passes(o) {
  const before = o.v;
  return before + o.boom;
}
for (let i = 0; i < 3; i++) {
  try {
    passes(a);
  } catch (e) {
    print(e instanceof RangeError, e.message);
  }
}

// A getter that reads a getter, on a chain of objects: recursion deeper than nested runs of
// the interpreter could go.
class Node {
  constructor(next) {
    this.next = next;
  }
  get depth() {
    return this.next === null ? 1 : 1 + this.next.depth;
  }
  set mark(x) {
    this.m = x;
    if (this.next !== null) this.next.mark = x + 1;
  }
}
let chain = null;
for (let i = 0; i < 1000; i++) chain = new Node(chain);
print(chain.depth);
// (The oracle's own stack bounds the depths here: a setter's frames are the larger.)
let short = chain;
for (let i = 0; i < 700; i++) short = short.next;
short.mark = 0;
let last = short;
while (last.next !== null) last = last.next;
print(last.m, chain.m);

// Unbounded recursion through a getter ends as any other.
class Loop {
  get again() {
    return this.again;
  }
}
try {
  new Loop().again;
} catch (e) {
  print(e instanceof RangeError);
}

// An assignment through a prototype in between meets the setter too (its `this` is that
// prototype, which gets the backing property the instances then do not have of their own).
Mid.prototype.v = "data";
print(readV(a), readV(b), readV(new Base(7)));
writeV(a, 3);
print(a._v, Object.keys(a).join(","));
delete a.v;
delete Mid.prototype.v;
print(readV(a), readV(b));

// A getter-only accessor written to, a setter-only one read.
class Half {
  get ro() {
    return 1;
  }
  set wo(x) {
    this.w = x;
  }
}
class HalfChild extends Half {}
const h = new HalfChild();
function readWo(o) {
  return o.wo;
}
function writeRo(o) {
  o.ro = 2;
}
for (let i = 0; i < 3; i++) {
  print(readWo(h));
  try {
    writeRo(h);
  } catch (e) {
    print(e instanceof TypeError);
  }
}

// Accessors of an object literal that is a function's prototype, with an arrow as the reader
// and a getter that calls back into the object.
function Maker() {
  this.items = [1, 2, 3];
}
Maker.prototype = {
  get total() {
    return this.items.reduce((s, x) => s + this.scale(x), 0);
  },
  scale(x) {
    return x * this.k;
  },
  set k(x) {
    this._k = x;
  },
  get k() {
    return this._k;
  },
};
const mk = new Maker();
const total = (o) => o.total;
for (let i = 1; i <= 3; i++) {
  mk.k = i;
  print(total(mk));
}

// Static accessors inherited by a derived class.
class Counter {
  static get count() {
    return this._count ?? 0;
  }
  static set count(x) {
    this._count = x;
  }
}
class Sub extends Counter {}
for (let i = 0; i < 4; i++) Sub.count = Sub.count + 1;
print(Sub.count, Counter.count, Object.keys(Sub).join(","));

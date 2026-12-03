// Reference counts around classes, prototypes, accessors and bound functions: every count the
// engine takes is given back, the prototype / constructor cycles it makes included (the stats
// executors require nothing live at the end).
class Node2 {
  next = null;
  constructor(v) {
    this.v = v;
  }
  get double() {
    return this.v * 2;
  }
}
class Leaf extends Node2 {
  constructor(v) {
    super(v);
    this.leaf = true;
  }
}
let total = 0;
for (let i = 0; i < 2000; i++) {
  const n = i % 2 ? new Leaf(i) : new Node2(i);
  total += n.double;
}
print(total);

// classes made in a loop: each with its own prototype, dropped after
let made = 0;
for (let i = 0; i < 50; i++) {
  const C = class extends Node2 {
    tag = i;
    static count = i;
  };
  const c = new C(i);
  made += c.tag + C.count + c.v;
}
print(made);

// functions whose prototype was made, and instances of them, dropped
for (let i = 0; i < 20; i++) {
  function F() {
    this.i = i;
  }
  F.prototype.get = function () {
    return this.i;
  };
  made += new F().get();
}
print(made);

// bound functions holding objects, and accessors holding closures
for (let i = 0; i < 100; i++) {
  const o = { v: i };
  const f = function (a) {
    return this.v + a;
  }.bind(o, 1);
  const acc = { get x() { return f(); }, set x(v) { o.v = v; } };
  acc.x = i + 1;
  total += acc.x;
}
print(total);

// a getter or ToPrimitive that throws while objects are in flight
for (let i = 0; i < 20; i++) {
  const bad = { valueOf() { throw new Error("v" + i); } };
  try {
    total += bad * 2;
  } catch (e) {
    total += 1;
  }
}
print(total);

// spread copies, deletes, and an exception thrown out of a constructor
for (let i = 0; i < 20; i++) {
  const s = { ...{ a: [i], b: { c: i } }, d: "x" };
  delete s.a;
  try {
    new (class {
      constructor() {
        this.big = [s, s];
        throw new Error("ctor");
      }
    })();
  } catch (e) {
    total += s.b.c;
  }
}
print(total);

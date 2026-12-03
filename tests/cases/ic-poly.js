// Sites that see several shapes: every kind of answer the shared cache holds (an own slot inline
// or past the inline slots, a method or an accessor up the chain, an add, a setter), mixed at one
// site, and the changes that void an answer.

class Base {
  constructor(i) {
    this.id = i;
    this.kind = "base";
  }
  label() {
    return this.kind + this.id;
  }
  get twice() {
    return this.id * 2;
  }
  set twice(x) {
    this.id = x / 2;
  }
}
class A extends Base {
  constructor(i) {
    super(i);
    this.a = 1;
  }
}
class B extends Base {
  constructor(i) {
    super(i);
    this.b1 = 1;
    this.b2 = 2;
    this.kind = "b";
  }
  label() {
    return "B:" + super.label();
  }
}
class C extends B {
  get twice() {
    return -this.id;
  }
  set twice(x) {
    this.id = -x;
  }
}

// Objects of many layouts with the same names in different slots.
function make(i) {
  switch (i % 6) {
    case 0:
      return new Base(i);
    case 1:
      return new A(i);
    case 2:
      return new B(i);
    case 3:
      return new C(i);
    case 4:
      return { kind: "lit", id: i, label: () => "lit" + i, twice: i * 2 };
    default: {
      const o = { z0: 0, z1: 1, z2: 2, z3: 3, z4: 4, z5: 5, z6: 6, z7: 7, z8: 8 };
      o.id = i;
      o.kind = "wide";
      o.label = function () {
        return this.kind + this.id;
      };
      o.twice = -1;
      return o;
    }
  }
}

function describe(o) {
  return o.label() + "/" + o.id + "/" + o.kind + "/" + o.twice;
}
function bump(o) {
  o.id = o.id + 100;
  o.twice = 10;
  o.fresh = o.kind;
  return o;
}

const objs = [];
for (let i = 0; i < 18; i++) objs.push(make(i));
let out = [];
for (const o of objs) out.push(describe(o));
print(out.join(" "));
out = [];
for (const o of objs) out.push(describe(bump(o)) + "/" + o.fresh);
print(out.join(" "));
print(Object.keys(objs[1]).join(","), Object.keys(objs[5]).length);

// The same sites again after the chain changed under the cached answers.
Base.prototype.label = function () {
  return "L" + this.id;
};
B.prototype.kind2 = 1;
out = [];
for (const o of objs.slice(0, 6)) out.push(describe(o));
print(out.join(" "));
delete B.prototype.label;
out = [];
for (const o of objs.slice(0, 6)) out.push(describe(o));
print(out.join(" "));

// One site: arrays, strings, objects and a function, read by `length` and by a name.
function len(x) {
  return x.length;
}
function nameOf(x) {
  return x.name;
}
const mixed = [[1, 2, 3], "four", { length: 5, name: "obj" }, function six(a, b) {}, [], { length: "seven" }, new A(8)];
out = [];
for (let r = 0; r < 3; r++) for (const m of mixed) out.push(len(m) + ":" + nameOf(m));
print(out.join(" "));

// A site that writes: an existing slot, an add, a setter and a read-only target, by turns.
function setX(o, v) {
  o.x = v;
}
class WithSetter {
  set x(v) {
    this.seen = (this.seen ?? 0) + v;
  }
}
class OnlyGetter {
  get x() {
    return "fixed";
  }
}
const targets = [{ x: 0 }, {}, new WithSetter(), { y: 1, x: 2 }, new WithSetter(), {}];
for (let r = 1; r <= 3; r++) {
  for (const t of targets) setX(t, r);
  try {
    setX(new OnlyGetter(), r);
  } catch (e) {
    out = e instanceof TypeError;
  }
}
print(JSON.stringify(targets), out);

// A prototype is the receiver at a site that caches adds: its change must be seen.
function Proto() {}
function tagIt(o, v) {
  o.tag = v;
}
function readTag(o) {
  return o.tag;
}
const inst = new Proto();
const plain1 = {};
const plain2 = { q: 1 };
for (let i = 0; i < 3; i++) {
  tagIt(plain1, i);
  tagIt(plain2, i);
  readTag(inst);
}
print(readTag(inst));
tagIt(Proto.prototype, "from proto");
print(readTag(inst), readTag(new Proto()));
tagIt(inst, "own");
print(readTag(inst), readTag(new Proto()));

// One property-read site that sees, in turn, a data property, an accessor, a prototype method and
// a prototype accessor of the same name, and one write site that sees a data property and a
// setter: an inline cache must cache data slots only, and re-check each new shape.
class WithMethod {
  v() {
    return "method";
  }
}
class WithGetter {
  get v() {
    return "proto getter";
  }
}
class Sub extends WithGetter {}
const objs = [
  { v: "data" },
  { get v() { return "own getter"; } },
  new WithMethod(),
  new WithGetter(),
  new Sub(),
  { v: "data again" },
];
function read(o) {
  return o.v;
}
const out = [];
for (let round = 0; round < 3; round++) {
  for (let i = 0; i < objs.length; i++) {
    const r = read(objs[i]);
    out.push(typeof r === "function" ? r.call(objs[i]) : r);
  }
}
print(out.join(", "));

// the same site, monomorphic first: it caches the data slot, then meets a getter on that shape's
// sibling, then the data property again
function readX(o) {
  return o.x;
}
const plain = { x: 1, y: 2 };
let sum = 0;
for (let i = 0; i < 100; i++) sum += readX(plain);
let getterReads = 0;
const getter = { get x() { getterReads++; return 10; }, y: 2 };
for (let i = 0; i < 10; i++) sum += readX(getter);
for (let i = 0; i < 10; i++) sum += readX(plain);
print(sum, getterReads);

// a write site: a data property, then a setter of the same name, then data again
let setterCalls = 0;
const targets = [{ w: 0 }, { set w(v) { setterCalls += v; } }, { w: 0 }];
function write(o, v) {
  o.w = v;
}
for (let round = 0; round < 3; round++) {
  for (let i = 0; i < targets.length; i++) write(targets[i], i + 1);
}
print(targets[0].w, targets[2].w, setterCalls);

// a method found on the prototype, then the same method shadowed by an own property
class Greeter {
  hi() {
    return "proto hi";
  }
}
const g1 = new Greeter();
const g2 = new Greeter();
g2.hi = () => "own hi";
const greet = [];
for (let i = 0; i < 4; i++) greet.push((i % 2 ? g2 : g1).hi());
print(greet.join(", "));

// an object grown past its inline slots: the overflow slots are read and written through a site
const grown = {};
for (let i = 0; i < 12; i++) grown["k" + i] = i;
function readK11(o) {
  return o.k11;
}
function writeK11(o, v) {
  o.k11 = v;
}
let t = 0;
for (let i = 0; i < 50; i++) {
  writeK11(grown, i);
  t += readK11(grown);
}
print(t, grown.k11, grown.k0);

// an add site: plain objects get the property; an object that inherits a setter of that name
// runs the setter, also once a data property in between that hid the setter is deleted
class Plain {}
let caught = 0;
class SetterBase {
  set w(v) {
    caught += v;
  }
}
class Middle extends SetterBase {
  w() {
    return "method";
  }
}
function addW(o, v) {
  o.w = v;
}
const seen = [];
for (let i = 0; i < 4; i++) {
  const p = new Plain();
  addW(p, i);
  const m = new Middle();
  addW(m, i);
  seen.push(p.w, m.w);
}
delete Middle.prototype.w;
for (let i = 0; i < 3; i++) {
  const m = new Middle();
  addW(m, 10);
  seen.push(m.w);
}
print(seen.join(" "), caught);

// `o.m()` passes o as `this`; a plain call passes undefined. Methods shared between objects of
// different shapes, called through nested members, array elements, and chained.
function getX() { return this.x; }
function setX(v) {
  this.x = v;
  return this;
}
function isUndef() { return this === undefined; }
const a = { x: 1, getX: getX, setX: setX };
const b = { y: 0, x: 2, getX: getX, setX: setX };
const c = { getX: getX, setX: setX, z: 9, w: 8, x: 3 };
let s = 0;
const objs = [a, b, c, a, c, b];
for (let i = 0; i < objs.length; i++) s = s * 10 + objs[i].getX();
print(s);
print(a.setX(10).getX(), b.setX(20).setX(21).getX(), c.setX(30).x, a.x, b.x);
// a method extracted and called plainly gets undefined
const o = { isUndef: isUndef, getX: getX };
const plain = o.isUndef;
print(o.isUndef(), plain(), isUndef());
// nested members and array elements as receivers
const outer = { inner: { x: 5, getX: getX }, list: [{ x: 6, getX: getX }] };
print(outer.inner.getX(), outer.list[0].getX(), outer["inner"].getX());
// a method that calls another method on this
const counter = {
  n: 0,
  add: function (k) {
    this.n += k;
    return this;
  },
  addTwice: function (k) { return this.add(k).add(k); },
  get: function () { return this.n; },
};
print(counter.addTwice(5).add(1).get(), counter.n);
// a method that returns a closure: the closure is a plain function, its own this is undefined
const maker = {
  v: 4,
  make: function () {
    const self = this;
    return function () { return self.v + (this === undefined ? 100 : 0); };
  },
};
print(maker.make()());
// the receiver is evaluated once
let evals = 0;
function recv() {
  evals++;
  return a;
}
print(recv().getX(), evals);

// A typed field whose name something up the prototype chain has (docs/language.md, "Typed
// fields"; docs/objects.md, "Class layouts"): an accessor of the class it extends, a default its
// prototype holds, a property of `Object.prototype`, one the prototype gets after instances were
// made. The instance is not given that field at its `new` (the program defines it when JS does,
// after the other fields, so the keys are printed sorted: docs/objects.md, "Class layouts"): an
// add, which leaves the instance an ordinary object, whose every read and write is JS's. Every
// result is the untyped text's.
class Base {
  _x = 0
  get x(): number { return this._x * 10 }
  set x(v: number) { this._x = v + 1 }
}
class Over extends Base {
  // @ts-ignore: a field over the parent's accessor (TypeScript refuses it; JS defines it).
  x: f64 = 3
  y: f64 = 4
  sum(): number { return this.x + this.y }
}
let s = 0
for (let i = 0; i < 100; i++) s += new Over().sum()
const o = new Over()
print(s, o.sum(), o._x, Object.keys(o).sort().join(), Object.getOwnPropertyDescriptor(o, "x")!.value)
// No contract: a string stored stays one.
;(o as any).y = "7"
print(typeof o.y, o.y)

// A default on the prototype, which the parent's constructor reads before the field is defined.
class Reader {
  seen: number
  constructor() { this.seen = (this as any).speed }
}
class Fast extends Reader {
  speed: f64 = 9
  boost: f64 = 1
  go(): number { return this.speed * this.boost + this.seen }
}
;(Fast.prototype as any).speed = 4
let g = 0
for (let i = 0; i < 100; i++) g += new Fast().go()
const f = new Fast() as any
f.boost = "2"
print(g, new Fast().go(), Object.keys(new Fast()).sort().join(), typeof f.boost)

// `Object.prototype` holds one of the names for a while.
class Point { w: f64 = 2; h: f64 = 3; area(): number { return this.w * this.h } }
;(Object.prototype as any).w = 100
const p1 = new Point()
delete (Object.prototype as any).w
const p2 = new Point()
let a = 0
for (let i = 0; i < 100; i++) a += p1.area() + p2.area()
print(a, p1.area(), p2.area(), Object.keys(p1).sort().join(), Object.keys(p2).sort().join())

// The prototype gets an accessor of a field's name after instances were made: those made before
// keep their own field; those made after get it when it is defined (a definition, which calls no
// setter), as JS does.
class Late { v: f64 = 1; constructor() { this.v = 5 } twice(): number { return this.v * 2 } }
const before = new Late()
const got: number[] = []
Object.defineProperty(Late.prototype, "v", { set(x: number) { got.push(x) }, get() { return -1 }, configurable: true })
const after = new Late()
let t = 0
for (let i = 0; i < 100; i++) t += before.twice() + after.twice()
print(t, before.twice(), after.twice(), got.join(), Object.keys(after).sort().join())

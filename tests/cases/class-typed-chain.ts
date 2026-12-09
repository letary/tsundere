// @jit: area, volume, weight
// Typed fields at every level of a chain (docs/language.md, "Typed fields"): each class's fields
// follow those of the classes it extends in its instances (the properties a constructor assigns
// too), so a field's slot depends on what the classes above declare; each guard proves the slot
// it reads. A method of the base class reads its fields off instances of every class below it and
// of a sibling; the classes below read the fields above them. Every result is the untyped text's.
class Shape2 {
  w: f64 = 1
  label = "shape"
  h: f64 = 1
  constructor(w: number, h: number) {
    this.w = w
    this.h = h
    this.made = 1
  }
  made: number
  area(): number { return this.w * this.h }
}
class Box3 extends Shape2 {
  kind = "box"
  d: f64 = 1
  n: i32 = 0
  constructor(w: number, h: number, d: number) {
    super(w, h)
    this.d = d
  }
  volume(): number { return this.w * this.h * this.d + this.n }
}
class Crate extends Box3 {
  density: f64 = 0.5
  count: i32 = 3
  weight(): number { return (this.w * this.h * this.d + this.n) * this.density * this.count + this.w * this.h }
  weight2(): number { return this.volume() * this.density * this.count + this.area() }
  grow(k: f64): void {
    this.w = this.w * k
    this.d = this.d + k
    this.count = this.count + 1
    this.n = this.n + 2
  }
}
// A sibling whose own fields come where `Box3`'s do.
class Flat extends Shape2 {
  z: f64 = 9
  tint: i32 = 4
  sum(): number { return this.z + this.tint + this.w }
}

const s = new Shape2(2, 3)
const b = new Box3(2, 3, 4)
const c = new Crate(1, 2, 3)
const f = new Flat(5, 6)
let total = 0
for (let i = 0; i < 200; i++) {
  total += s.area() + b.area() + c.area() + f.area()
  total += b.volume() + c.volume() + c.weight() + f.sum()
}
print(total, s.area(), b.volume(), c.weight(), f.sum())
for (let i = 0; i < 5; i++) c.grow(1.5)
print(c.w, c.h, c.d, c.n, c.count, c.weight().toFixed(4), c.weight2().toFixed(4))
print(JSON.stringify(c))
print(Object.keys(f).join(), Object.keys(c).join())
// The base's method called with each instance as `this`, through one site.
const shapes: Shape2[] = [s, b, c, f, new Crate(4, 4, 4), new Flat(1, 1)]
let areas = 0
for (let i = 0; i < 300; i++) for (const x of shapes) areas += x.area()
print(areas)

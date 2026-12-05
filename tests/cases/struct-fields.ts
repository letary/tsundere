// Struct classes (docs/language.md, "Struct classes"): the SDK's style of vector math, its fields
// read and written through guards that hit on the struct's instances and miss on everything else a
// `Vec3Like` may be (a tuple, an array, a typed array, a plain object, another class's instance),
// where the code as written runs. Every result is the untyped program's (node blesses it).
type Vec3Like = Vec3 | readonly [number, number, number] | number[] | Float32Array

const cx = (v: { x?: number } | ArrayLike<number>): number => (v as { x?: number }).x ?? (v as ArrayLike<number>)[0]
const cy = (v: { y?: number } | ArrayLike<number>): number => (v as { y?: number }).y ?? (v as ArrayLike<number>)[1]
const cz = (v: { z?: number } | ArrayLike<number>): number => (v as { z?: number }).z ?? (v as ArrayLike<number>)[2]

class Vec3 implements Struct {
  x: f64
  y: f64
  z: f64
  constructor(x: number | Vec3Like = 0, y = 0, z = 0) {
    if (typeof x === "number") { this.x = x; this.y = y; this.z = z }
    else { this.x = cx(x); this.y = cy(x); this.z = cz(x) }
  }
  set(x: number, y: number, z: number): this { this.x = x; this.y = y; this.z = z; return this }
  add(v: Vec3Like): Vec3 { return new Vec3(this.x + cx(v), this.y + cy(v), this.z + cz(v)) }
  sub(v: Vec3Like): Vec3 { return new Vec3(this.x - cx(v), this.y - cy(v), this.z - cz(v)) }
  scale(s: number): Vec3 { return new Vec3(this.x * s, this.y * s, this.z * s) }
  negate(): Vec3 { return new Vec3(-this.x, -this.y, -this.z) }
  dot(v: Vec3Like): number { return this.x * cx(v) + this.y * cy(v) + this.z * cz(v) }
  cross(v: Vec3Like): Vec3 {
    const bx = cx(v), by = cy(v), bz = cz(v)
    return new Vec3(this.y * bz - this.z * by, this.z * bx - this.x * bz, this.x * by - this.y * bx)
  }
  lengthSq(): number { return this.x * this.x + this.y * this.y + this.z * this.z }
  addIn(v: Vec3): this { this.x += v.x; this.y += v.y; this.z += v.z; return this }
  mulIn(k: number): this { this.x *= k; this.y *= k; this.z *= k; return this }
  toArray(): number[] { return [this.x, this.y, this.z] }
}

// Another struct whose `x` is in the same slot, and a plain class with the same names.
class Quat implements Struct {
  x: f64 = 0
  y: f64 = 0
  z: f64 = 0
  w: f64 = 1
  constructor(x = 0, y = 0, z = 0, w = 1) { this.x = x; this.y = y; this.z = z; this.w = w }
}
class Plain {
  x = 7
  y = 8
  z = 9
}
// An int32 field.
class Cell implements Struct {
  i: i32
  j: i32
  constructor(i: number, j: number) { this.i = i; this.j = j }
  sum(o: Cell): number { return (this.i + o.i) | (this.j ^ o.j) }
}

const a = new Vec3(1, 2, 3)
const b = new Vec3([4, 5, 6])
const show = (v: Vec3) => print(v.x, v.y, v.z)
show(a)
show(b)
show(a.add(b))
show(a.sub(b).scale(0.5))
show(a.cross(b).negate())
print(a.dot(b), a.lengthSq(), b.lengthSq())

// Misses: what a `Vec3Like` can be besides a Vec3.
show(a.add([10, 20, 30]))
show(a.add(new Float32Array([0.5, 1.5, 2.5])))
show(a.add({ x: 1, y: 1, z: 1 } as any))
show(a.add(new Plain() as any))
show(a.add(new Quat(1, 2, 3, 4) as any))
print(a.dot([1, 0, 0]), a.dot(new Quat(1, 1, 1) as any), a.dot(new Plain() as any))
show(new Vec3(new Quat(5, 6, 7) as any))
show(new Vec3({ x: "1", y: 2, z: 3 } as any))
// A method called on what is not a Vec3: `this` misses.
show(Vec3.prototype.add.call({ x: 1, y: 2, z: 3 }, b))
print(Vec3.prototype.dot.call([1, 2, 3] as any, b))

// In place, through fields.
const p = new Vec3(0, 0, 0)
for (let i = 0; i < 5; i++) p.addIn(b).mulIn(0.5)
show(p)
const q: Vec3 = { x: 1, y: 2, z: 3 } as any
q.x += 10
q.y *= 2
print(q.x, q.y, q.z)

// int32 fields wrap as `| 0` does.
const c1 = new Cell(5, 6)
const c2 = new Cell(2 ** 31 - 1, 3)
print(c1.sum(c2), c2.i + 1, c1.sum({ i: 1, j: 2 } as any))

// Iteration, spread, keys, JSON: an ordinary instance's.
print(JSON.stringify(a), Object.keys(b).join(), { ...a }.z, a.toArray().join(), a instanceof Vec3)
for (const k in b) print(k, (b as any)[k])

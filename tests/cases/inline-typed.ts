// @env: TSUN_INLINE_OWN=1
// Inlined bodies with declared types (docs/language.md, "Inlined calls"): a method's `f64` / `i32`
// parameters are gates at the body's entry and its result is held to its type, as in the call;
// a class's typed fields read through `this` in a body inlined into a function, a method of typed
// fields inlined into another, a result of an `i32` method used as an index, the receiver's
// fields declared `number`.
class V3 {
  x: f64 = 0
  y: f64 = 0
  z: f64 = 0
  constructor(x: f64, y: f64, z: f64) {
    this.x = x
    this.y = y
    this.z = z
  }
  dot(o: V3): f64 {
    return this.x * o.x + this.y * o.y + this.z * o.z
  }
  get len2(): f64 {
    return this.dot(this)
  }
  scale(k: f64): f64 {
    return this.x * k
  }
  slot(i: i32): i32 {
    return i & 3
  }
}

class Body {
  hp: number
  armor: number
  constructor(hp: number, armor: number) {
    this.hp = hp
    this.armor = armor
  }
  hit(d: number): number {
    return this.hp - d * (1 - this.armor)
  }
}

function sum(vs: V3[]): f64 {
  let s: f64 = 0
  for (let i = 0; i < vs.length; i++) {
    const v = vs[i]
    s += v.dot(vs[0]) + f64(v.len2) + v.scale(2)
  }
  return s
}

const vs = [new V3(1, 2, 3), new V3(4, 5, 6), new V3(0.5, -1, 2)]
print(sum(vs), sum(vs))
const xs = [10, 20, 30, 40]
print(xs[vs[0].slot(6)], vs[1].slot(7), vs[2].scale(3))
const b = new Body(100, 0.25)
print(b.hit(8), b.hit(0), new Body(50, 0).hit(50))

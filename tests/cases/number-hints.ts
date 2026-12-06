// `number` on a field of an ordinary class, a property of an object type, a variable, a parameter
// or a result is a hint: arithmetic that reads such a place is typed code, each read converted
// (`+x`). A program whose declarations hold computes what its text computes; the last block
// prints what a place that holds no number gives.
interface Hit { amount: number; from?: string; scale?: number }
type Cfg = { gravity: number; drag: number; name: string }
class Body {
  x: number = 0
  vx: number = 2
  hp: number = 100
  speed: number = 3
  label: string = "b"
  count: number | undefined
  step(dt: number) {
    this.x = this.x + this.vx * dt
    this.hp = this.hp - dt * this.speed
  }
  area(): number {
    const r = this.speed
    return r * r * 3 + this.vx
  }
  hurt(h: Hit) {
    this.hp = this.hp - h.amount * 2 * (h.scale ?? 1)
    return this.label + this.hp
  }
  missing() {
    return [this.count === undefined, this.count ?? 7, typeof this.count, this.count! * 2, -this.count!].join()
  }
}
const CFG: Cfg = { gravity: 9.8, drag: 0.5, name: "c" }
function fall(v: number, dt: number, c: Cfg): number {
  return v + c.gravity * dt - c.drag * v * dt
}
function twice(b: Body): number { return b.area() * 2 + fall(1, 0.5, CFG) }
function typedPlace(n: number, c: Cfg): f64 {
  const g: f64 = c.gravity
  const d: f64 = n
  return g * d
}
const half = (n: number): number => n / 2
const b = new Body()
b.step(0.5)
b.step(0.25)
console.log(b.x, b.hp, b.area(), b.hurt({ amount: 1.5 }), b.hurt({ amount: 1, scale: 2 }))
console.log(fall(1, 0.5, CFG), twice(b), typedPlace(2, CFG), half(5) + half(3) * 2, b.missing())
// The loop the JIT compiles: the same values every time.
let s = 0
for (let i = 0; i < 2000; i++) { b.step(0.001); s += fall(i, 0.01, CFG) + b.area() }
console.log(Math.round(b.x * 1e6) / 1e6, Math.round(s))
// Places that hold no number: `-`, `*`, `/` convert as JavaScript does; `+` adds numbers where
// the text would join a string (the deviation: docs/language.md, "Number hints").
const anyB = b as any
anyB.vx = "4"
anyB.speed = "2"
console.log(b.area(), anyB.vx + 1, half("9" as any), fall("1" as any, 0.5, CFG))
anyB.speed = undefined
console.log(b.area(), b.hurt({ amount: null as any }))
anyB.speed = { valueOf() { return 6 } }
console.log(b.area())
// A variable declared `number` that the tree assigns while it is read.
function reassigned(n: number, k: number): number {
  return n * 2 + (n = k) * 3 + n
}
function counted(n: number): number {
  let t: number = 0
  for (let i = 0; i < 3; i++) t = t + n * i
  return t - n
}
console.log(reassigned(2, 5), counted(4), reassigned("3" as any, 1))

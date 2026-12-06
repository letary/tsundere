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
// One instruction reads and converts a number property (`GetPropN`), whatever the receiver is:
// several shapes at one site, a getter, a prototype's property, a property past the inline slots,
// an object made a dictionary, a proxy, a primitive, a missing property; null and undefined raise.
interface Sized { size: number }
function area2(s: Sized): number { return s.size * s.size }
class Small { size: number = 2 }
class Wide { pad = 1; size: number = 3 }
class Lazy { get size(): number { return 4 } }
class Inherited {}
;(Inherited.prototype as any).size = 5
const many: any = {}
for (let i = 0; i < 40; i++) many["k" + i] = i
many.size = 6
const dict: any = { a: 1, size: 7, b: 2 }
delete dict.a
const proxied = new Proxy({ size: 8 }, {})
const shapes: any[] = [new Small(), new Wide(), new Lazy(), new Inherited(), many, dict, proxied, { size: 9 }, { size: 1.5 }, "str", {}, { size: "10" }]
for (let round = 0; round < 3; round++) console.log(shapes.map(area2).join())
let sum = 0
for (let i = 0; i < 3000; i++) sum += area2(shapes[i % 9])
console.log(sum)
for (const bad of [null, undefined]) {
  try { area2(bad as any) } catch (e) { console.log((e as Error).constructor.name) }
}
// The slot's shape is cached; the value in it is not: a number, then none, then a number.
const one = new Small() as any
const seen: number[] = []
for (const v of [2, "3", undefined, 2.5, { valueOf() { return 4 } }, 1]) { one.size = v; seen.push(area2(one)) }
console.log(seen.join())
// `<`, `<=`, `>`, `>=` of declared numbers compare doubles (the reads converted); `===` converts
// nothing: two missing numbers are equal, and a missing one is below and above nothing.
interface Span { min: number; max: number; pad?: number }
class Unit {
  x: number = 0; hp: number = 100; range: number = 5; armor: number | undefined
  near(o: Unit) { return o.x - this.x < this.range && this.hp > 0 }
  clamp(s: Span) { if (this.x < s.min) this.x = s.min; else if (this.x > s.max) this.x = s.max; return this.x }
  state() { return [this.hp > 0 ? "up" : "down", this.hp >= 100, this.hp <= 99.5, this.armor === undefined, this.armor! < 1, this.armor! >= 1].join() }
  same(o: Unit) { return this.armor === o.armor && this.hp === o.hp }
}
const u1 = new Unit(), u2 = new Unit()
u2.x = 3
const span: Span = { min: -1, max: 2 }
console.log(u1.near(u2), u2.clamp(span), u1.state(), u1.same(u2), (span.pad as any) < 1, (span.pad as any) > -1)
let hits = 0
for (let i = 0; i < 3000; i++) { u2.x = i % 7 - 3; if (u1.near(u2)) hits++; hits += u2.clamp(span) }
console.log(hits)
;(u1 as any).hp = "50"
console.log(u1.state(), u1.near(u2), u1.same(u2))
// A parameter declared `number` is converted once, where the body starts, when no use of it can
// tell `x` from `+x`; a use that can (a test against undefined, a value passed on, a string made
// of it) leaves it as the caller gave it.
function scaled(v: number, k: number) { return v * k + v / k - k }
function optional(v: number, k?: number) { return k === undefined ? v : v * k }
function passed(v: number, out: any[]) { out.push(v); return v * 2 }
function shown(v: number) { return "v=" + v + " " + v * 2 }
function assigned(v: number, k: number) { v = v * k; if (k > 2) v = v + 1; return v }
function stepped(v: number, n: number) { let s = 0; for (let i = 0; i < n; i++) s += v * i; return s }
const seenValues: any[] = []
console.log(scaled(6, 3), scaled("6" as any, 3), scaled(undefined as any, 3), optional(4), optional(4, 2), passed("5" as any, seenValues), typeof seenValues[0], shown("7" as any), assigned(2, 3), stepped(1.5, 4))

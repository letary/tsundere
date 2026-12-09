// @jit: len2, step, scaled, dist
// Typed fields (docs/language.md, "Typed fields"): `f64` / `i32` on a field of an ordinary class,
// beside fields of any other kind, a private field, an accessor and methods. Its methods read and
// write the fields through guards; a function that is given an instance by its declared type
// reads them so too. The program keeps its declarations: every result is its untyped text's
// (node blesses it).
class Body {
  x: f64 = 0
  y: f64 = 0
  vx: f64 = 1.5
  vy: f64 = -0.5
  hits: i32 = 0
  name: string
  tags: string[] = []
  #mass = 2
  constructor(name: string, x: number, y: number) {
    this.name = name
    this.x = x
    this.y = y
  }
  get mass(): number { return this.#mass }
  len2(): number { return this.x * this.x + this.y * this.y }
  step(dt: f64): void {
    this.x = this.x + this.vx * dt
    this.y = this.y + this.vy * dt
    this.hits = this.hits + 1
  }
  scaled(k: f64): number { return (this.x + this.y) * k * this.#mass }
}

function dist(a: Body, b: Body): number {
  const dx = a.x - b.x, dy = a.y - b.y
  return Math.sqrt(dx * dx + dy * dy)
}

const a = new Body("a", 3, 4)
const b = new Body("b", 0, 0)
print(a.len2(), a.mass, a.name, a.tags.length, a.hits)
for (let i = 0; i < 300; i++) {
  a.step(0.01)
  b.step(0.02)
}
let d = 0, s = 0
for (let i = 0; i < 300; i++) {
  d += dist(a, b)
  s += a.scaled(0.5)
}
print(a.x.toFixed(6), a.y.toFixed(6), a.hits, b.hits, d.toFixed(6), s.toFixed(6))
print(JSON.stringify(b), Object.keys(a).join())
// Many instances through one site, and integers that stay integers.
let sum = 0
const all: Body[] = []
for (let i = 0; i < 50; i++) all.push(new Body("n" + i, i, i * 0.5))
for (const o of all) {
  o.step(1)
  sum += o.len2() + o.hits
}
print(sum.toFixed(4), all[7].hits, typeof all[7].hits, Number.isInteger(all[49].x * 2))
// An i32 field written past the int32 range by arithmetic the text does as doubles: the field
// keeps what `x | 0` keeps, and the text here only ever stores int32s.
class Counter {
  n: i32 = 0
  big: f64 = 2 ** 31
  bump(): number { this.n = (this.n + 7) | 0; return this.n + this.big }
}
const c = new Counter()
let last = 0
for (let i = 0; i < 1000; i++) last = c.bump()
print(c.n, last)

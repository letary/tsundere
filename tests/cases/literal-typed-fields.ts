// @jit: step, energy, total, cloud, vec, dist2
// Object literals of a type with properties declared `f64` / `i32` (docs/language.md, "Typed
// fields"; docs/objects.md, "Literal layouts"): a literal that is the value of a binding, of a
// function's result, of a class's field, of a parameter of the module's function it is passed to
// or of a property of such a literal is made in its type's typed layout, its keys in its own
// order. Functions given such an object by its declared type
// read and write its properties through guards, in loops hot enough to be compiled; an object of
// the type made another way (an ordinary literal, two key orders of one type) is read the same.
// The program keeps its declarations: every result is its untyped text's (node blesses it).
type Vec2 = { x: f64; y: f64 }
interface Body {
  pos: Vec2
  vx: f64
  vy: f64
  hits: i32
  name: string
}

function step(b: Body, dt: f64): void {
  b.pos.x = b.pos.x + b.vx * dt
  b.pos.y = b.pos.y + b.vy * dt
  b.hits = b.hits + 1
}
function energy(b: Body): f64 {
  return 0.5 * (b.vx * b.vx + b.vy * b.vy) + b.pos.x * b.pos.y
}
function total(bs: Body[], n: i32): number {
  let s = 0
  for (let k = 0; k < n; k++) {
    for (const b of bs) {
      step(b, 0.25)
      s += energy(b)
    }
  }
  return s
}

// A binding's literal, with a nested one; integer literals in `f64` properties, a fraction in an
// `i32` one is never written (TypeScript's `number`).
const a: Body = { pos: { x: 1, y: 2 }, vx: 1.5, vy: -0.5, hits: 0, name: "a" }
// The same type, its keys in another order: another layout of the type.
const b: Body = { name: "b", hits: 2, vy: 2, vx: 0, pos: { y: -1, x: 3 } }
// A function's result.
function made(k: number): Body {
  return { pos: { x: k, y: k * 2 }, vx: k / 4, vy: 1, hits: k | 0, name: "m" + k }
}
const c = made(3)
// An arrow's result, and a literal through `as` and parentheses.
const vec = (x: number, y: number): Vec2 => ({ x, y })
const d: Body = ({ pos: vec(0.5, 0.25), vx: 2, vy: 2, hits: 1, name: "d" }) as Body
// An ordinary object of the type (no declaration where it is made).
const plain = { pos: { x: 1, y: 1 }, vx: 1, vy: 1, hits: 0, name: "p" }

print("made", JSON.stringify(a), JSON.stringify(b), JSON.stringify(c), JSON.stringify(d))
print("keys", Object.keys(a).join(), Object.keys(b).join(), Object.keys(b.pos).join())
print("total", total([a, b, c, d, plain], 200))
print("after", a.pos.x, a.pos.y, a.hits, b.pos.x, b.hits, c.pos.y, d.pos.x, plain.hits, plain.pos.x)

// Many objects of one type, made in a loop by a function: each a typed literal.
function cloud(n: i32): number {
  let s = 0
  for (let i = 0; i < n; i++) {
    const p: Vec2 = { x: i, y: i * 0.5 }
    const q = vec(p.y, p.x)
    s += p.x * q.x + p.y - q.y
  }
  return s
}
print("cloud", cloud(2000))

// Arguments: a literal passed to a function of the module whose parameter is declared with the
// type is made in its layout (a method's, or a function's the module assigns, is not).
function dist2(p: Vec2, q: Vec2): number {
  const dx = p.x - q.x
  const dy = p.y - q.y
  return dx * dx + dy * dy
}
let far = 0
for (let i = 0; i < 500; i++) far += dist2({ x: i, y: 0 }, { y: i * 0.5, x: 1 }) + dist2(vec(i, i), { x: 0, y: 0 })
print("args", far)

// A class's field whose type is such a type: its literal is made in the type's layout.
class Ship {
  at: Vec2 = { x: 10, y: 20 }
  speed: number = 3
  move(dt: f64): void {
    this.at.x = this.at.x + this.speed * dt
    this.at.y = this.at.y - dt
  }
}
const ship = new Ship()
for (let i = 0; i < 300; i++) ship.move(0.5)
print("ship", ship.at.x, ship.at.y, JSON.stringify(ship))

// Typed properties beside methods, a getter-free method shorthand, `super` in a method, a
// shorthand property and an `i32` read in a bitwise expression.
type Counter = { n: i32; step: i32; bump(): number; label: string }
const step0 = 3
const counter: Counter = {
  n: 0,
  step: step0,
  bump() { this.n = (this.n + this.step) | 0; return this.n & 0xff },
  label: "c",
}
let bumps = 0
for (let i = 0; i < 100; i++) bumps += counter.bump()
print("counter", counter.n, bumps, counter.label, Object.keys(counter).join())
const withSuper: Counter = {
  n: 1,
  step: 1,
  bump() { return this.n + super.hasOwnProperty.call(this, "n") },
  label: String(1),
}
print("super", withSuper.bump())

// Values that are numbers of the other kind, and expressions: computed, then held as the slot's
// kind (an integer stays the integer, -0 stays -0 in an f64 property).
type Mixed = { f: f64; i: i32; g: f64 }
const big = 2 ** 31 - 1
const m: Mixed = { f: big, i: big, g: -0 }
print("mixed", m.f, m.i, Object.is(m.g, -0), m.f + m.i)

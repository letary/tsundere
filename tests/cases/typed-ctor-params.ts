// A class constructor declares f64 / i32 parameters as a method does: each is a gate at its entry
// (docs/language.md, "Functions called as values"), so its body is typed code. Given numbers, as
// here, the program is the untyped one's (node blesses it); typed-ctor-gates.ts has the rest.
class V implements Struct {
  x: f64
  y: f64
  n: i32
  constructor(x: f64, y: f64, n: i32) { this.x = x; this.y = y; this.n = n }
  len(): f64 { return Math.sqrt(this.x * this.x + this.y * this.y) }
}
// typed code in the body: arithmetic, a counter, a closure capturing a typed parameter
class Grid {
  cells: number[]
  sum: number
  constructor(w: i32, h: i32, scale: f64) {
    this.cells = []
    let s: f64 = 0
    const n: i32 = i32(w * h)
    for (let i: i32 = 0; i < n; i++) {
      const v: f64 = i * scale
      this.cells.push(v)
      s += v
    }
    const half = (): f64 => scale / 2
    this.sum = s + half()
  }
}
// a derived constructor: its parameters are gates before `super(...)`
class Base {
  k: number
  constructor(k: f64) { this.k = k * 10 }
}
class Derived extends Base {
  m: number
  constructor(k: f64, m: i32) {
    super(k + 1)
    this.m = m
  }
}
// a class expression, a constructor that tests a typed parameter, a field initialiser
const Pt = class implements Struct {
  a: f64
  b: f64
  constructor(a: f64, flip: i32) {
    if (flip) { this.a = -a; this.b = a } else { this.a = a; this.b = -a }
  }
}
class Counted {
  id = Counted.next++
  static next = 1
  w: number
  constructor(w: f64) { this.w = w * this.id }
}
function many(): f64 {
  let t: f64 = 0
  for (let i: i32 = 0; i < 100; i++) {
    const v = new V(i, 2, i)
    t += v.len() + v.n
  }
  return t
}
print(many())
const g = new Grid(3, 2, 0.5)
print(g.cells.join(" "), g.sum)
print(JSON.stringify(new Derived(2, 3)), new Derived(0.5, -7) instanceof Base)
print(JSON.stringify(new Pt(1.5, 1)), JSON.stringify(new Pt(2, 0)))
print(new Counted(1.5).w, new Counted(1.5).w, new Counted(2).w)
// `new.target` is the class's, and a call without `new` throws as it does untyped
class NT {
  t: boolean
  constructor(x: f64) { this.t = new.target === NT && x > 0 }
}
print(new NT(1).t, new NT(-1).t)
try {
  ;(V as any)(1, 2, 3)
} catch (e) {
  print((e as Error).constructor.name, (e as Error).message)
}

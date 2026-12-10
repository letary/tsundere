// A static method declared to return `f64` / `i32` gives a number where it is called on the
// class (`Vec3.dot(a, b)`, a namespace class: `Mathf.lerp(a, b, t)`), as an instance method does;
// a lone read of a field declared `i32` flows into an `i32` place with no gate written.
class Vec3 {
  x: f64 = 0
  y: f64 = 0
  constructor(x: f64, y: f64) { this.x = x; this.y = y }
  static dot(a: Vec3, b: Vec3): f64 { return a.x * b.x + a.y * b.y }
}
class Mathf {
  static lerp(a: f64, b: f64, t: f64): f64 { return a + (b - a) * t }
  static randomInt(min: f64, max: f64): i32 { return i32(Math.floor(min + 0.5 * (max - min + 1))) }
  static name2(): string { return "m" }
}
class Cam {
  _zoom: f64 = 2
  _n: i32 = 3
  get zoom(): f64 { return this._zoom }
  get n(): i32 { return this._n }
  half(): f64 { const z: f64 = this._zoom; return z / 2 }
}
function use(p: Vec3, q: Vec3, t: number): number {
  const d = Vec3.dot(p, q)
  const l = Mathf.lerp(d, 5, t) * 2
  const r = Mathf.randomInt(1, 4) + 1
  return d + l + r
}
let s = 0
for (let i = 0; i < 4; i++) s += use(new Vec3(i, 1), new Vec3(2, i), i * 0.25)
const c = new Cam()
console.log(s, c.zoom, c.n, c.half(), Mathf.name2())

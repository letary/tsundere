// What a program sees of a struct's instance is an ordinary instance's: its own enumerable fields
// in order (keys, entries, spread, JSON, for..in, Object.assign from it), iteration through the
// class's Symbol.iterator, instanceof, its methods found on the prototype. node blesses it.
class Vec2 implements Struct {
  x: f64
  y: f64
  constructor(x = 0, y = 0) { this.x = x; this.y = y }
  *[Symbol.iterator](): Iterator<number> { yield this.x; yield this.y }
  get length(): number { return Math.hypot(this.x, this.y) }
  toString(): string { return `(${this.x}, ${this.y})` }
}
const v = new Vec2(3, 4)
print(Object.keys(v).join(), JSON.stringify(Object.entries(v)), JSON.stringify({ ...v, z: 5 }))
print(JSON.stringify(v), JSON.stringify([v, new Vec2()]), `${v}`, String(v), v.length)
const [a, b] = v
print(a, b, [...v].join(), Array.from(v).length, Math.max(...v))
for (const k in v) print(k, (v as any)[k])
print(v instanceof Vec2, Object.getPrototypeOf(v) === Vec2.prototype, v.constructor === Vec2, typeof v)
print(JSON.stringify(Object.assign({}, v)), Object.values(new Vec2(1.5, -2)).join())
print(Object.getOwnPropertyNames(v).join(), v.hasOwnProperty("x"), "y" in v, "z" in v)
const copy = JSON.parse(JSON.stringify(v))
print(copy.x + copy.y, copy instanceof Vec2)

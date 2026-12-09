// @jit: area, grow
// A typed property whose name `Object.prototype` has, or gets (docs/objects.md, "Literal
// layouts"): a literal defines its properties, so each is its own from the start, as in JS,
// whatever its prototype chain holds: a method of `Object.prototype`, a property the program puts
// there, a setter the program defines there before or after the literal is made. Nothing up the
// chain is called or read where the literal's own property is. Every result is the untyped text's.
type Box = { w: f64; h: f64; constructor: i32; isPrototypeOf: f64 }

function area(b: Box): number { return b.w * b.h + b.constructor + b.isPrototypeOf }
function grow(b: Box, k: f64): void {
  b.w = b.w * k
  b.constructor = b.constructor + 1
  b.isPrototypeOf = b.isPrototypeOf + 0.5
}

const b1: Box = { w: 2, h: 3, constructor: 1, isPrototypeOf: 0 }
let s = 0
for (let i = 0; i < 200; i++) {
  grow(b1, 1.001)
  s += area(b1)
}
print("own", s.toFixed(6), b1.constructor, b1.isPrototypeOf, Object.keys(b1).join(), Object.prototype.hasOwnProperty.call(b1, "constructor"))

// A setter on `Object.prototype` of a typed property's name, defined before the literal is made:
// the literal defines its own property and the setter never runs; a write later is the own
// property's.
const called: string[] = []
Object.defineProperty(Object.prototype, "h", { set(v: unknown) { called.push("set h " + v) }, get() { return -1 }, configurable: true })
const b2: Box = { w: 4, h: 5, constructor: 2, isPrototypeOf: 1 }
for (let i = 0; i < 200; i++) grow(b2, 1)
b2.h = 6
;(b2 as any).h = 7
print("setter before", area(b2), b2.h, called.length, Object.keys(b2).join())

// The same name gets a setter after a literal was made: that literal keeps its own property.
type Pt = { px: f64; py: f64 }
function sum(p: Pt): number { return p.px + p.py }
const p1: Pt = { px: 1, py: 2 }
Object.defineProperty(Object.prototype, "px", { set(v: unknown) { called.push("set px " + v) }, get() { return 100 }, configurable: true })
const p2: Pt = { px: 3, py: 4 }
let t = 0
for (let i = 0; i < 200; i++) {
  p1.px = p1.px + 1
  p2.px = p2.px + 1
  t += sum(p1) + sum(p2)
}
print("setter after", t, p1.px, p2.px, called.length, ({} as any).px)

// A data property of the name on `Object.prototype`: shadowed by the literal's own.
;(Object.prototype as any).py = 1000
const p3: Pt = { px: 0, py: 0 }
for (let i = 0; i < 200; i++) p3.py = p3.py + 2
print("data", sum(p3), ({} as any).py)
delete (Object.prototype as any).h
delete (Object.prototype as any).px
delete (Object.prototype as any).py
print("restored", sum(p1), sum(p2), sum(p3), area(b2), b2.h, called.length)

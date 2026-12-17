// @jit: spread, at
// Arrays of an object type whose properties are declared `f64` / `i32` (docs/language.md, "Object
// literals"): `Finger[]` of an interface or of an alias predicts its elements as a place of the
// type, so `a[i].x`, `const p = a[i]` and `a[i].x op= e` read and write through guards, and an
// array literal that is the value of a place declared `T[]` makes its object literals in the
// type's layout. Elements not of the layout (an ordinary literal, a class's instance, JSON, a
// replaced element, a hole, past the end) are read as written. The program keeps its
// declarations: every result is its untyped text's (node blesses it).
interface Finger { id: i32; x: f64; y: f64 }
type Pt = { x: f64; y: f64 }
interface Shape { name: string; pts: Pt[] }

// A binding's array literal: each object literal in the type's layout.
const fingers: Finger[] = [{ id: 1, x: 10, y: 20 }, { id: 2, x: 30, y: 5 }]
// Elements made other ways: a binding of the type, an ordinary literal, JSON, a class's instance.
const third: Finger = { id: 3, x: -4, y: 8 }
fingers.push(third)
fingers.push({ id: 4, x: 1.5, y: 2.5 })
fingers.push(JSON.parse('{"id":5,"x":7,"y":-7}'))
class F { id: i32 = 6; x: f64 = 0.25; y: f64 = 0.75 }
fingers.push(new F())
// Keys in another order: another layout of the type.
fingers.push({ y: 9, x: 3, id: 7 } as Finger)

function spread(a: Finger[]): f64 {
  let s = 0
  for (let i = 0; i < a.length; i++) {
    const dx = a[i].x - a[0].x
    const dy = a[i].y - a[0].y
    s += Math.sqrt(dx * dx + dy * dy) + a[i].id
  }
  return s
}
function moveAll(a: Finger[], dx: f64, dy: f64): void {
  for (let i = 0; i < a.length; i++) {
    const p = a[i]
    p.x = p.x + dx
    a[i].y += dy
    a[i].id = a[i].id + 1
  }
}
let total = 0
for (let k = 0; k < 300; k++) {
  total += spread(fingers)
  moveAll(fingers, 0.5, -0.25)
}
print("fingers", total, JSON.stringify(fingers))

// An element replaced by an object of another shape, and one that left its layout.
fingers[1] = { id: 20, x: 0, y: 0 }
;(fingers[0] as any).extra = true
fingers[2] = { x: 1, y: 1, id: 0, z: 5 } as any
for (let k = 0; k < 60; k++) moveAll(fingers, 1, 1)
print("replaced", spread(fingers), JSON.stringify(fingers.slice(0, 3)))

// Past the end, and a hole: the read throws as written.
function at(a: Finger[], i: i32): f64 {
  return a[i].x * 2
}
for (let k = 0; k < 60; k++) at(fingers, 0)
try {
  print("past", at(fingers, 99))
} catch (e) {
  print("past", (e as Error).constructor.name)
}
const holes: Finger[] = [{ id: 1, x: 1, y: 1 }, , { id: 3, x: 3, y: 3 }] as Finger[]
try {
  print("hole", at(holes, 2), at(holes, 1))
} catch (e) {
  print("hole", (e as Error).constructor.name, holes.length, 1 in holes)
}

// An alias's array, a function's result and a class's field whose literals hold such arrays.
function square(k: f64): Pt[] {
  return [{ x: 0, y: 0 }, { x: k, y: 0 }, { x: k, y: k }, { x: 0, y: k }]
}
function sumAlias(ps: Pt[]): f64 {
  let s = 0
  for (const p of ps) s += p.x * 2 + p.y
  for (let i = 0; i < ps.length; i++) s += ps[i].x - ps[i].y
  return s
}
let sa = 0
for (let k = 0; k < 200; k++) sa += sumAlias(square(k))
print("alias", sa)

// Nested: an array of the type in a property of a literal of another type, and an array of them.
const shapes: Shape[] = [
  { name: "tri", pts: [{ x: 0, y: 0 }, { x: 4, y: 0 }, { x: 0, y: 3 }] },
  { name: "sq", pts: square(2) },
]
function nested(ss: Shape[]): f64 {
  let s = 0
  for (let i = 0; i < ss.length; i++) {
    const pts = ss[i].pts
    for (let j = 0; j < pts.length; j++) {
      pts[j].x = pts[j].x + 0.5
      s += ss[i].pts[j].x * pts[j].y
    }
  }
  return s
}
let sn = 0
for (let k = 0; k < 200; k++) sn += nested(shapes)
print("nested", sn, JSON.stringify(shapes[0]))

// Long literals (appended past the first elements) and literals inside parentheses and `as`.
const many: Pt[] = []
for (let i = 0; i < 70; i++) many.push({ x: i, y: -i })
const long: Pt[] = [
  { x: 0, y: 1 }, { x: 1, y: 2 }, { x: 2, y: 3 }, { x: 3, y: 4 }, { x: 4, y: 5 }, { x: 5, y: 6 }, { x: 6, y: 7 },
  { x: 7, y: 8 }, { x: 8, y: 9 }, { x: 9, y: 10 }, { x: 10, y: 11 }, { x: 11, y: 12 }, { x: 12, y: 13 },
  { x: 13, y: 14 }, { x: 14, y: 15 }, { x: 15, y: 16 }, { x: 16, y: 17 }, { x: 17, y: 18 }, { x: 18, y: 19 },
  { x: 19, y: 20 }, { x: 20, y: 21 }, { x: 21, y: 22 }, { x: 22, y: 23 }, { x: 23, y: 24 }, { x: 24, y: 25 },
  { x: 25, y: 26 }, { x: 26, y: 27 }, { x: 27, y: 28 }, { x: 28, y: 29 }, { x: 29, y: 30 }, { x: 30, y: 31 },
  { x: 31, y: 32 }, { x: 32, y: 33 }, { x: 33, y: 34 }, { x: 34, y: 35 }, { x: 35, y: 36 }, { x: 36, y: 37 },
  { x: 37, y: 38 }, { x: 38, y: 39 }, { x: 39, y: 40 }, { x: 40, y: 41 }, { x: 41, y: 42 }, { x: 42, y: 43 },
  { x: 43, y: 44 }, { x: 44, y: 45 }, { x: 45, y: 46 }, { x: 46, y: 47 }, { x: 47, y: 48 }, { x: 48, y: 49 },
  { x: 49, y: 50 }, { x: 50, y: 51 }, { x: 51, y: 52 }, { x: 52, y: 53 }, { x: 53, y: 54 }, { x: 54, y: 55 },
  { x: 55, y: 56 }, { x: 56, y: 57 }, { x: 57, y: 58 }, { x: 58, y: 59 }, { x: 59, y: 60 }, { x: 60, y: 61 },
  { x: 61, y: 62 }, { x: 62, y: 63 }, { x: 63, y: 64 }, { x: 64, y: 65 }, ({ x: 65, y: 66 }), { x: 66, y: 67 } as Pt,
]
print("long", sumAlias(many), sumAlias(long), long.length, JSON.stringify(long[66]))
// A literal with a spread is an ordinary array.
const spreadLit: Pt[] = [...square(1), { x: 9, y: 9 }]
print("spread", sumAlias(spreadLit))

// @jit: makeU, loopU
// A field initialised with `undefined` by name is a constant (`fresh::constant`) where it is the
// global's: the class's `new` is made without its call (`NewStruct`) and its constructor defines
// its fields at once (`InitFields`), each `undefined` its value. Where a binding of that name is
// in the class's scope (a parameter, a block's `const`, the class's own name), the initialiser
// reads that binding, and the class is the `new` as written. Also: the field overwritten later,
// many instances made and dropped, a class that extends one, a `new` compiled before its class
// (a hoisted function), a string field (still the `new` as written); compiled and interpreted.
class U {
  x: f64 = 0
  h: object | undefined = undefined
  k = void 0
  n = null
  constructor(x: number) {
    this.x = x
  }
  sum(): f64 { return this.x + (this.h === undefined ? 1 : 2) }
}

function makeU(i: f64): U { return new U(i) }
function loopU(n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) s = s + makeU(f64(i)).sum()
  return s
}

const keys = (o: object) => Object.keys(o).join(",")
const show = (o: any) => keys(o) + " " + Object.values(o).map(String).join(",")

const u = makeU(2)
print(show(u), "h" in u, u.h === undefined, Object.getOwnPropertyDescriptor(u, "h")!.writable)
// Overwritten later: each instance its own.
const w = makeU(3)
w.h = { id: 1 }
print(show(w), (w.h as any).id, makeU(4).h, w.sum(), u.sum())
// Many made and dropped; some kept.
print(loopU(1000), loopU(3))
const kept: U[] = []
for (let i = 0; i < 200; i++) {
  const v = makeU(i)
  if (i % 50 === 0) {
    v.h = [i]
    kept.push(v)
  }
}
print(kept.map(show).join(" | "))

// A class that extends one: its own fields after the parent's.
class V extends U {
  more = undefined
  tail: f64 = 1
}
const v = new V(5)
print(show(v), v instanceof U, v.sum())

// A `new` compiled before its class (a hoisted function).
function early(x: number): Later { return new Later(x) }
class Later {
  a = undefined
  b: f64 = 0
  constructor(b: number) { this.b = b }
}
print(show(early(6)), show(new Later(7)))

// `undefined` shadowed: a parameter, a block's `const`, the class's own name.
function param(undefined: number) {
  class P {
    u = undefined
    again(): P { return new P() }
  }
  return new P().again()
}
print(show(param(5)))
{
  const undefined = "block"
  class B {
    u = undefined
    constructor(x: number) {}
    again(): B { return new B(1) }
  }
  print(show(new B(0).again()))
}
const Named = class undefined {
  u = undefined
  again() { return new Named() }
}
print(new Named().again().u === Named)

// A string field beside them: the `new` as written.
class S {
  type = "s"
  h = undefined
  x: f64 = 0
  constructor(x: number) { this.x = x }
}
const made: S[] = []
for (let i = 0; i < 100; i++) made.push(new S(i))
print(show(made[0]), show(made[99]))

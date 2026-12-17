// @jit: makeE, loopE, makeZ
// A field initialised with a string literal (`fresh::Direct::strings`): the class's `new` is
// still made without its call (`NewStruct`), the string loaded into the window after the call's
// arguments as an argument of its own; its layout's value is a placeholder, and its constructor
// defines its fields as written (no `InitFields`). What a program computes is JS's: the same text
// in two fields, a string field the constructor stores a parameter into, one assigned later, the
// strings beside undefined, null and numbers, a constructor of no arguments, a class that extends
// one, many instances made and dropped, a `new` compiled before its class; and the misses, the
// `new` as written with the strings it loaded left in dead registers: a number field given no
// number, a setter put up the chain under a name the constructor assigns. Compiled and
// interpreted; nothing leaks (the stats executors).
class E {
  readonly type = "ev"
  id: i32 = 0
  x: f64 = 0
  same = "ev"
  u = undefined
  n = null
  k = 3
  note: string
  constructor(x: f64, id: i32) {
    this.x = x
    this.id = id
  }
  sum(): f64 { return this.x + this.id + this.k }
}

function makeE(x: f64, id: i32): E { return new E(x, id) }
function loopE(n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) {
    const e = makeE(f64(i), i)
    s = s + e.sum() + e.type.length + e.same.length
  }
  return s
}

// The constructor stores its parameter into the string field on one path, not on the other.
class O {
  t = "o"
  v: f64 = 0
  constructor(v: f64, t?: string, own?: boolean) {
    this.v = v
    if (own) {
      this.t = t as string
    }
  }
}

// No arguments at all.
class Z {
  a = "z"
  b = "zz"
}
function makeZ(): Z { return new Z() }

const keys = (o: object) => Object.keys(o).join(",")
const show = (o: any) => keys(o) + " " + Object.values(o).map(String).join(",")

const e = makeE(1.5, 2)
print(show(e), e.type === e.same, e.sum(), Object.getOwnPropertyDescriptor(e, "type")!.writable)
print(loopE(1000), loopE(3))
// Assigned later: each instance its own.
const e2 = makeE(2, 3)
;(e2 as any).type = "changed"
e2.same = "other"
print(show(e2), makeE(0, 0).type, e.type)
print(show(new O(1)), show(new O(2, "mine", true)), show(new O(3, "not", false)))
print(show(makeZ()), makeZ().a + makeZ().b)

// Many made and dropped; some kept.
const kept: E[] = []
for (let i = 0; i < 5000; i++) {
  const v = makeE(i, i & 7)
  if (i % 1000 === 0) kept.push(v)
}
print(kept.map((v) => v.type + v.x).join(" "))

// A class that extends one: the parent's constructor defines its fields as written.
class F extends E {
  more = "more"
  y: f64 = 1
}
const f = new F(4, 5)
print(show(f), f instanceof E, f.sum())

// A `new` compiled before its class (a hoisted function).
function early(x: number): Later { return new Later(x) }
class Later {
  tag = "later"
  b: f64 = 0
  constructor(b: number) { this.b = b }
}
print(show(early(6)), show(new Later(7)))

// Misses: a number field given no number (the constructor runs and converts it, as the generic
// `new` does: here only compared), then a setter up the chain under a name the constructor
// assigns.
const m1 = new E("7" as any, 1)
const m2 = Reflect.construct(E, ["7", 1]) as E
print(keys(m1) === keys(m2), String(m1.x) === String(m2.x), m1.type, m1.same)
for (let i = 0; i < 100; i++) new E({} as any, i)
class G {
  type = "g"
  declare tag: string
  constructor(tag: string) { this.tag = tag }
}
function makeG(tag: string): G { return new G(tag) }
for (let i = 0; i < 100; i++) makeG("t" + i)
const log: string[] = []
Object.defineProperty(G.prototype, "tag", { set(v) { log.push("tag=" + v) }, get() { return "got" }, configurable: true })
const g = makeG("a")
print(log.join(","), keys(g), g.type, g.tag)
for (let i = 0; i < 100; i++) makeG("b")
print(log.length, loopE(10))

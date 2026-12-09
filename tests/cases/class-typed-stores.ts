// @engine: a typed field of an ordinary class holds a number of its kind while the instance keeps its layout (docs/language.md, "Typed fields"): what goes around TypeScript is converted, and a field read before it is defined is 0
// Code that goes around TypeScript, on an ordinary class's typed fields: every store converts as a
// Float64Array element's does (`+x`, `x | 0` for an i32), from any code (untyped, cached,
// generic, `Object.assign`, `defineProperty`, `Reflect.set`, an initialiser, a constructor's
// assignment); a field read before its initialiser ran is 0. A private field (an internal key)
// keeps the layout typed. The instance can still get a property, lose one or
// change its prototype: it is then an ordinary object, whose stores convert nothing. node keeps
// strings and reads undefined: this output is the engine's, by design.
class V {
  x: f64 = 0
  n: i32 = 0
  s = "s"
  #p = 1
  constructor(x: any) {
    this.x = x
  }
  sum(): number { return this.x + this.n + this.#p }
}

const v = new V("2.5")
const u: any = v
print("made", v.x, typeof v.x, v.n, v.sum())
// Stores from untyped code: generic, then cached (the same site in a loop).
const values: any[] = ["7", true, null, undefined, "x", { valueOf() { return 4.5 } }, 2 ** 40 + 3, -0.5]
for (const val of values) {
  u.x = val
  u.n = val
  print(String(val), u.x, typeof u.x, u.n, typeof u.n)
}
u.s = 5
print("any field", u.s, typeof u.s)
// A valueOf that throws: the field keeps its value.
u.x = 1
try { u.x = { valueOf() { throw new Error("no") } } } catch (e) { print("threw", (e as Error).message, u.x) }
Reflect.set(u, "x", "8")
Object.assign(u, { n: "9.9" })
Object.defineProperty(u, "x", { value: "1e3" })
print("builtins", v.x, v.n, typeof v.x)

// Initialisers that are no numbers: converted as the definition is made.
class W {
  a: f64 = "3" as any
  b: i32 = { valueOf() { return 7.9 } } as any
  c: f64 = undefined as any
}
const w = new W()
print("initialisers", w.a, typeof w.a, w.b, w.c)

// A field read before its initialiser ran: the parent's constructor calls a method the class
// overrides, which reads the class's typed field (0) and a field of no kind (undefined).
class Parent {
  seen: string
  constructor() { this.seen = this.describe() }
  describe(): string { return "parent" }
}
class Kid extends Parent {
  k: f64 = 5
  name = "kid"
  describe(): string { return "kid " + this.k + " " + this.name }
}
const kid = new Kid()
print("early", kid.seen, kid.k)

// Leaving the layout: from then on a store converts nothing.
const off = new V(1) as any
off.extra = 1
off.x = "11"
print("off", off.x, typeof off.x)
const back = new V(1) as any
delete back.n
back.n = "4"
print("deleted", back.n, typeof back.n, Object.keys(back).join())

// A constructor's assignment that reaches a setter of the class adds nothing: the name is not in
// the layout, and the typed fields beside it keep their contract.
class Dial {
  _turn = 0
  angle: f64 = 0
  set turn(v: number) { this._turn = v * 2 }
  get turn(): number { return this._turn }
  constructor(t: number) { this.turn = t }
}
const d: any = new Dial(3)
d.angle = "1.5"
print("setter", d.turn, d.angle, typeof d.angle, Object.keys(d).join())

// @engine: an object literal made in a typed layout holds numbers of their kinds in its typed properties while it keeps the layout (docs/language.md, "Typed fields"): what goes around TypeScript is converted, the literal's own values included
// Code that goes around TypeScript, on literals made in their types' layouts (docs/objects.md,
// "Literal layouts"): every store into a typed property converts as a Float64Array element's does
// (`+x`, `x | 0` for an i32), from any code: the literal's own values (each right after it is
// made, before the next one's), untyped code (generic, then cached), `Object.assign`,
// `defineProperty`, `Reflect.set`, typed code given a value of another kind. A valueOf runs where
// the value is stored. Once the object leaves its layout (a property added), a store converts
// nothing. node keeps the values as they are: this output is the engine's, by design.
type V = { x: f64; n: i32; s: string }

const log: string[] = []
const loud = (tag: string, v: number) => ({ valueOf() { log.push(tag); return v } })
const v: V = { x: "2.5" as any, n: loud("n", 7.9) as any, s: (log.push("s"), "s") }
print("made", v.x, typeof v.x, v.n, typeof v.n, v.s, log.join())

// Stores from untyped code: generic, then cached (the same site in a loop).
const u: any = v
const values: any[] = ["7", true, null, undefined, "x", { valueOf() { return 4.5 } }, 2 ** 40 + 3, -0.5, [3], 1n]
for (const val of values) {
  try {
    u.x = val
    u.n = val
    print(String(val), u.x, typeof u.x, u.n, typeof u.n)
  } catch (e) {
    print(String(val), (e as Error).constructor.name, u.x, u.n)
  }
}
u.s = 5
print("any property", u.s, typeof u.s)
// A valueOf that throws: the property keeps its value.
u.x = 1
try { u.x = { valueOf() { throw new Error("no") } } } catch (e) { print("threw", (e as Error).message, u.x) }
Reflect.set(u, "x", "8")
Object.assign(u, { n: "9.9" })
Object.defineProperty(u, "x", { value: "1e3" })
print("builtins", v.x, v.n, typeof v.x, Object.getOwnPropertyDescriptor(v, "n")!.value)

// A literal's values that are no numbers: each converted as it is stored, in the literal's order;
// one that throws ends the literal there.
type W = { a: f64; b: i32; c: f64; d: f64 }
const order: string[] = []
const w: W = { a: loud("a", 1.5) as any, b: (order.push("b"), "12.7") as any, c: undefined as any, d: [] as any }
print("values", w.a, w.b, w.c, w.d, log.join())
try {
  const bad: W = { a: 1, b: 1n as any, c: (order.push("c after the throw"), 3), d: 4 }
  print("not reached", bad.a)
} catch (e) {
  print("BigInt", (e as Error).constructor.name, order.join())
}

// Typed code given values of another kind by its declared type: guarded writes convert nothing
// (they write numbers); untyped writes into the same object convert.
function bump(p: V, by: f64): void {
  p.x = p.x + by
  p.n = p.n + 1
}
const t: V = { x: 0, n: 0, s: "t" }
for (let i = 0; i < 200; i++) bump(t, 0.5)
;(t as any).n = "41"
bump(t, 0.5)
print("typed", t.x, t.n, typeof t.n)

// Leaving the layout: from then on a store converts nothing.
const off = { x: 1, n: 2, s: "o" } as V
const off2: V = { x: 1, n: 2, s: "o" }
;(off2 as any).extra = 1
;(off2 as any).x = "11"
print("off", (off as any).x = "3", typeof off.x, off2.x, typeof off2.x)

// The object literals of an array literal that is the value of a place declared `V[]` are made in
// the layout, and so are those `push` and `a[i] = ` give it: their values convert. An object made
// elsewhere (JSON) converts nothing; read in arithmetic through the array's type, its string adds
// where the text would join (the hints' deviation, docs/language.md "How typed code is compiled").
const vs: V[] = [{ x: "1.5" as any, n: 2.9 as any, s: "a" }, { x: 3, n: "-4.5" as any, s: "b" }]
vs.push({ x: "5" as any, n: 6.5, s: "c" })
vs[1] = { x: 0, n: "9.5" as any, s: "d" }
;(vs[0] as any).n = "8.8"
print("array", vs[0].x, typeof vs[0].x, vs[0].n, vs[1].n, vs[2].x, typeof vs[2].x, vs[2].n)
const json: V[] = [JSON.parse('{"x":"7","n":1,"s":"j"}')]
function plus(a: V[]): number {
  return a[0].x + a[0].n
}
print("json", typeof json[0].x, plus(json), plus(vs))
// A receiver declared `V[]` that is no array: its `push` gets an object made in the layout.
const fake: V[] = { push(o: any) { print("fake", typeof o.x, o.n); return 0 } } as any
fake.push({ x: "2" as any, n: 3.7, s: "f" })

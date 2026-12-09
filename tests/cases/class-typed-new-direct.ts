// @jit: makeV, makeP, viaOwn, loopMade
// `new C(...)` of an ordinary class whose constructor, on the path the call's constant arguments
// choose, only stores its parameters into its fields, and whose field initialisers are constants
// (`NewStruct`, `fresh.rs`): no call, the instance made with its fields given (an argument, else
// its initialiser's constant). What a program computes is JS's: the instance's prototype, its
// fields, their values and their order (the class's fields, then what its constructor assigns), an
// `f64` field given an int32 or -0, a reference field the same object, an array given to an `f64[]`
// field made dense; and every other path as written: the constructor's other branches, a typed
// field given no number (the same `new` through `Reflect.construct`, which always runs the
// constructor: the conversions and their `valueOf` order are the class's own), fewer arguments
// than a store takes, a class with no constructor, a class named in its own method, a function
// declared before the class that makes one; compiled and interpreted.
class V {
  x: f64 = 0
  y: f64 = 0
  z: f64 = 0
  n: i32 = 7
  w: f64 = 1
  tag = 3
  on = true
  none = null
  later: string
  constructor(x: number, y: number, z: number) {
    this.x = x
    this.y = y
    this.z = z
  }
  sum(): f64 { return this.x + this.y + this.z + this.n + this.w }
  scaled(k: f64): V { return new V(this.x * k, this.y * k, this.z * k) }
}

// The constructor's own assignments after the fields, a typed parameter (a gate stored into a
// number field: an `f64` one into an `i32` field), a reference, a dense array, a branch on a
// parameter.
class P {
  m: f64[] = null as any
  k: i32 = 0
  declare label: string
  declare ref: object
  constructor(k: f64, label: string, ref: object, src: number[], own?: boolean) {
    this.k = k
    this.label = label
    this.ref = ref
    if (own) {
      this.m = src as f64[]
      return
    }
    this.m = src.slice() as f64[]
  }
}

class Q {
  a: f64 = 0.5
  b: i32 = -2
}

class R {
  r: f64 = 0
  constructor(r: number) { this.r = r }
  static unit(): R { return new R(1) }
}

function early(x: number): Later { return new Later(x) }
class Later {
  v: f64 = 0
  constructor(v: number) { this.v = v }
}

const keys = (o: object) => Object.keys(o).join(",")
const show = (o: any) => keys(o) + " " + JSON.stringify(o)

function makeV(i: f64): V { return new V(i, i + 0.5, 2) }
function makeP(k: f64, src: number[]): P { return new P(k, "p", src, src, true) }
function viaOwn(v: V, n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) s = s + v.scaled(1.5).sum()
  return s
}
function loopMade(n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) {
    const v = makeV(f64(i))
    s = s + v.sum() + f64(v.tag)
  }
  return s
}

const v = new V(1, 2, 3)
print(show(v), v instanceof V, Object.getPrototypeOf(v) === V.prototype, v.sum(), "later" in v, v.later)
print(loopMade(100), loopMade(3), show(makeV(1.25)))
print(viaOwn(v, 50), show(v.scaled(2)))
// An int32, -0 and a double past an int32 into f64 fields, as their stores convert them.
const ints = new V(1 | 0, -0, 2 ** 31)
print(ints.x, Object.is(ints.y, -0), ints.z, ints.sum())
// A reference stays the object it was; an array given to an `f64[]` field is made dense where it is.
const arr = [1, 2, 3]
const ref = { id: 9 }
const p = makeP(3, arr)
print(keys(p), p.k, p.label, p.ref === ref, p.ref === arr, p.m === arr, p.m.join(","))
const p2 = new P(-2, "q", ref, arr, false)
print(keys(p2), p2.k, p2.ref === ref, p2.m === arr, p2.m.join(","))
for (let i = 0; i < 20; i++) makeP(i, [i, i + 1])
print(makeP(3, [4, 5]).m.join(","))
// No constructor; the class named in its own method; one made before its declaration ran in the
// text (a hoisted function).
print(show(new Q()), show(R.unit()), early(4).v, show(early(5)))
// A typed field given no number: the constructor runs (the gates of P's `k`, the stores' own
// conversions of V's), as the generic `new` runs it (what a typed field holds then is the
// engine's: docs/language.md, "Typed fields"; here only compared).
const l1: string[] = []
const l2: string[] = []
const num = (log: string[], name: string, r: number) => ({ valueOf() { log.push(name); return r } })
const d1 = new V(num(l1, "x", 10) as any, num(l1, "y", 20) as any, 3)
const d2 = Reflect.construct(V, [num(l2, "x", 10), num(l2, "y", 20), 3]) as V
const same = (a: any, b: any) => keys(a) === keys(b) && Object.keys(a).every((k) => String(a[k]) === String(b[k]))
print(l1.join(",") === l2.join(","), same(d1, d2), keys(d1))
const s1 = new V("3" as any, null as any, undefined as any)
print(same(s1, Reflect.construct(V, ["3", null, undefined])), keys(s1))
const g1: string[] = []
const g2: string[] = []
const pk = new P(num(g1, "k", 4.5) as any, "g", ref, [1], true)
const pk2 = Reflect.construct(P, [num(g2, "k", 4.5), "g", ref, [1], true]) as P
print(g1.join(",") === g2.join(","), String(pk.k) === String(pk2.k), keys(pk))
// Fewer arguments than the stores take: the constructor runs, the missing ones undefined.
const short = new (V as any)(4)
print(same(short, Reflect.construct(V, [4])), short.x, keys(short))
// Made many times, kept: each one its own.
const kept: V[] = []
for (let i = 0; i < 100; i++) kept.push(makeV(i))
print(kept[0].x, kept[99].y, kept[50] !== kept[51], kept[7].sum())

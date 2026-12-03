// @engine: a struct's field is a number of its kind always (`tsundere_core::structs`): what goes around TypeScript is converted, refused, or reads 0
// Code that goes around TypeScript: every store into a field converts as a Float64Array element
// does (`+x`, `x | 0` for an i32), from any code (untyped, cached, generic, `Object.assign`,
// `defineProperty`, `Reflect.set`); a property cannot be added or deleted; a field read before
// the constructor writes it is 0. node keeps strings and adds properties: this output is the
// engine's, by design.
class V implements Struct {
  x: f64
  y: f64
  n: i32
  constructor(x: number, y: number) {
    print("before", this.x, this.y, this.n)
    this.x = x
    this.y = y
  }
  sum(): number { return this.x + this.y + this.n }
}

const v = new V(1, 2)
const u: any = v
// Stores from untyped code: generic, then cached (the same site in a loop).
const values: any[] = ["7", true, null, undefined, "x", { valueOf() { return 4.5 } }, 2 ** 40 + 3, -0.5]
for (const val of values) {
  u.x = val
  u.n = val
  print(String(val), u.x, typeof u.x, u.n, typeof u.n)
}
u.y = "3"
print(v.sum(), typeof v.y)
// A valueOf that throws: the field keeps its value.
try {
  u.x = { valueOf() { throw new Error("no number") } }
} catch (e) {
  print("caught", (e as Error).message, v.x)
}
// Through the builtins.
Object.assign(v, { x: "11", y: "12.5", n: "-3.9" })
print(v.x, v.y, v.n, typeof v.x)
Object.defineProperty(v, "x", { value: "21" })
print(v.x, typeof v.x)
Reflect.set(v, "y", "22")
print(v.y, typeof v.y)
// Neither added nor deleted, nor given another prototype or an accessor.
for (const f of [
  () => { u.w = 1 },
  () => { delete u.x },
  () => Object.defineProperty(v, "x", { get() { return 1 } }),
  () => Object.setPrototypeOf(v, null),
]) {
  try {
    f()
    print("allowed")
  } catch (e) {
    print("TypeError", e instanceof TypeError)
  }
}
print(Object.isExtensible(v), Object.isSealed(v), Object.isFrozen(v), Object.getOwnPropertyDescriptor(v, "x")!.configurable)
// The prototype is closed: no method is replaced (`V.prototype.sum = ...` is an error of the build).
const proto: any = V.prototype
try {
  proto.sum = () => 0
} catch (e) {
  print("prototype", e instanceof TypeError)
}
print(Object.isFrozen(V.prototype), v.sum())
// Frozen, it is an ordinary frozen object: read as any, written never.
Object.freeze(v)
try {
  u.x = 5
} catch (e) {
  print("frozen", e instanceof TypeError, v.x, v.sum())
}
// As a WeakMap's key it stays a struct.
const w = new V(3, 4)
const wm = new WeakMap<object, number>()
wm.set(w, 1)
;(w as any).x = "8"
print(w.x, typeof w.x, wm.get(w), w.sum())

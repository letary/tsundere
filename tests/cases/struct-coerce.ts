// @engine: a typed field is a number of its kind while its instance keeps its class's layout (`tsundere_core::structs`): what goes around TypeScript is converted
// The program of a former class with typed fields (an ordinary class whose fields are `f64` / `i32`, each
// given 0), and code that goes around TypeScript: every store into a field converts as a
// Float64Array element does (`+x`, `x | 0` for an i32), from any code (untyped, cached, generic,
// `Object.assign`, `defineProperty`, `Reflect.set`), as long as the instance keeps its layout. A
// property added or deleted, a field made an accessor, a new prototype, `freeze` do what JS does,
// and the instance is an ordinary object from then on, whose stores convert nothing. node keeps
// strings: this output is the engine's, by design.
class V {
  x: f64 = 0
  y: f64 = 0
  n: i32 = 0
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
// Added, deleted, given another prototype or an accessor, as JS does: each on an instance of its
// own, which is an ordinary object from then on (its stores convert nothing).
const made: any[] = []
for (const f of [
  (o: any) => { o.w = 1 },
  (o: any) => { delete o.y },
  (o: any) => Object.defineProperty(o, "n", { get() { return 1 }, configurable: true }),
  (o: any) => Object.setPrototypeOf(o, null),
]) {
  const o: any = new V(5, 6)
  f(o)
  o.x = "9"
  made.push(o)
  print("allowed", o.x, typeof o.x, Object.keys(o).join())
}
print(Object.isExtensible(v), Object.isSealed(v), Object.isFrozen(v), Object.getOwnPropertyDescriptor(v, "x")!.configurable)
// The prototype is an ordinary one: a method is replaced.
const proto: any = V.prototype
const sum = proto.sum
proto.sum = () => 0
print(Object.isFrozen(V.prototype), v.sum())
proto.sum = sum
// Frozen, it is an ordinary frozen object: read as any, written never.
Object.freeze(v)
try {
  u.x = 5
} catch (e) {
  print("frozen", e instanceof TypeError, v.x, v.sum())
}
// As a WeakMap's key it keeps its layout (the entry is an internal key).
const w = new V(3, 4)
const wm = new WeakMap<object, number>()
wm.set(w, 1)
;(w as any).x = "8"
print(w.x, typeof w.x, wm.get(w), w.sum())

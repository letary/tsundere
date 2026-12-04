// @jit: twice, half
// A struct field read alone into an inferred local is one instruction (`GetFieldNF` / `GetFieldNW`,
// `interp/fields.rs`): the field on the struct's shape, anything else read as written and
// converted (`+x`): a plain object's property, a string, a getter (which runs once, and may throw),
// undefined and null receivers (the TypeError the read raises), a `valueOf`. Each is what the
// untyped text computes, so node prints the same.
class P implements Struct {
  x: f64
  n: i32
  constructor(x: number, n: number) {
    this.x = x
    this.n = n
  }
}
function twice(p: P): number {
  const v = p.x
  return v * 2
}
function half(p: P): number {
  const v = p.n
  return v - 0.5
}
let reads = 0
const getter = {
  get x() {
    reads++
    return 21
  },
  get n() {
    throw new RangeError("no n")
  },
}
const inputs: any[] = [new P(1.5, 3), { x: 4, n: 5 }, { x: "7", n: "8" }, getter, { x: { valueOf: () => 10 }, n: true }, {}, [1, 2], "str", 5]
for (let k = 0; k < 3; k++) {
  for (const p of inputs) {
    let a: any, b: any
    try {
      a = twice(p)
    } catch (e) {
      a = (e as Error).constructor.name
    }
    try {
      b = half(p)
    } catch (e) {
      b = (e as Error).constructor.name + ": " + (e as Error).message
    }
    print(a, b)
  }
}
for (const p of [undefined, null]) {
  try {
    twice(p as any)
  } catch (e) {
    print((e as Error).constructor.name + ": " + (e as Error).message)
  }
}
print("getter reads", reads)
let s = 0
for (let i = 0; i < 1000; i++) s += twice(new P(i, i)) + half(new P(0, i))
print(s)

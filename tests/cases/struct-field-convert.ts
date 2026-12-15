// @jit: twice, half
// @engine: an `i32` field read alone into a local nobody annotated is an `i32` (docs/language.md, "Inference"): where the receiver is not the instance and has no number there, the local holds `x | 0` (0 - 0.5) where the text holds undefined (NaN): lines 6-9 of each round
// A typed field read alone into an inferred local: an `f64` one is one instruction (`GetFieldNF`,
// `interp/fields.rs`): the field on the instance's shape, anything else read as written and
// converted (`+x`): a plain object's property, a string, a getter (which runs once, and may throw),
// undefined and null receivers (the TypeError the read raises), a `valueOf`. Each is what the
// untyped text computes. An `i32` one is the read as written, then `x | 0`: the same for every
// number the declaration allows, 0 for what is no number.
class P {
  x: f64 = 0
  n: i32 = 0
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

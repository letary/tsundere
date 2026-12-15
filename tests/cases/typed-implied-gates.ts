// @engine: a typed place converts what flows into it where no gate is written (docs/language.md, "Declared types"): `+x` / `x | 0` at the store, earlier than the text converts; an i32's unproven step that overflows is a RangeError
// The untyped text (node) prints "31", NaN, 4294967296, 2.9 -2.9, 2147483656.1, "5" 2, no.
function dyn(o: any): f64 { const a: f64 = o.x; return a + 1 }
print(dyn({ x: "3" }))
print(dyn({}))
// int32 arithmetic into an i32 place wraps, as i32(a * b)
function wrap(a: i32, b: i32): i32 { return a * b }
print(wrap(65536, 65536))
// an f64 into an i32 place is i32(x)
function trunc(x: f64): i32 { const k: i32 = x; return k }
print(trunc(2.9), trunc(-2.9))
// x op= e on an i32: x = i32(x op e)
function acc(o: any): i32 {
  let s: i32 = 2147483647
  s += 1
  let t: i32 = 0
  t += o.k
  t *= 3
  return s + t
}
print(acc({ k: 2.7 }))
// `||` gives its test's value, converted by the place
function pick(a: f64, b: any): f64 { const h: f64 = a || b; return h }
print(pick(0, "5"), pick(2, "5"))
// a step the counter proof does not reach is checked
function step(): string {
  let i: i32 = 2147483647
  try { i++ } catch (e) { return (e as Error).name }
  return "no"
}
print(step())

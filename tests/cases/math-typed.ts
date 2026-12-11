// `Math.f(x)` whose result flows into typed code is one instruction (`MathNF`: the double, with no
// call and no conversion) when the function is the realm's and the arguments are numbers, and the
// call as written and `+x` of its result otherwise. Every line is what node prints.
// @jit: all, sum, len
function all(x: f64, y: f64): f64 {
  let s: f64 = 0
  s += Math.sqrt(x) + Math.abs(y) + Math.floor(x) + Math.ceil(y) + Math.round(x) + Math.trunc(y) + Math.sign(y)
  s += Math.min(x, y) + Math.max(x, y) + Math.sin(x) + Math.cos(y) + Math.atan2(x, y) + Math.hypot(x, y) + Math.pow(x, 2)
  s += Math.tan(x) + Math.exp(y) + Math.log(x) + Math.log2(x) + Math.cbrt(x) + Math.fround(x) + Math.atan(x) + Math.asin(0.5) + Math.acos(0.5)
  return s
}
let t: f64 = 0
for (let i: i32 = 0; i < 300; i++) t += all(i * 0.37 + 0.1, 3.3 - i * 0.11)
console.log(t)
// Each function alone, on the values where a result is an integer, -0, an infinity or NaN.
function each(x: f64, y: f64): string {
  const a: f64 = Math.sqrt(x), b: f64 = Math.abs(x), c: f64 = Math.floor(x), d: f64 = Math.ceil(x), e: f64 = Math.round(x), f: f64 = Math.trunc(x), g: f64 = Math.sign(x)
  const h: f64 = Math.min(x, y), i: f64 = Math.max(x, y), j: f64 = Math.pow(x, y), k: f64 = Math.hypot(x, y), l: f64 = Math.atan2(x, y), m: f64 = Math.fround(x)
  return [a, b, c, d, e, f, g, h, i, j, k, l, m, 1 / c, 1 / d, 1 / e, 1 / f, 1 / g, 1 / h, 1 / i].join()
}
for (const [x, y] of [[4, 2], [-0.4, 0], [0, -0], [-0, 0], [2.5, -2.5], [-2.5, 3], [NaN, 1], [1, NaN], [Infinity, -Infinity], [1e300, 1e300], [0.1, 0.2]]) console.log(each(x, y))
// An argument that is no number is the call's to convert, once; a variable is read where it is.
function any(o: any, p: any): f64 { const v: f64 = Math.sqrt(o) + Math.max(o, p); return v }
let calls = 0
const obj = { valueOf() { calls++; return 9 } }
console.log(any(16, 2), any("16", "20"), any(obj, obj), calls, any(undefined, 1), any(null, -1), any(true, [3]), any(16n === 16n ? 4 : 0, 1))
try { any(1n, 1) } catch (e) { console.log((e as Error).constructor.name) }
function own(x: f64): f64 { x = Math.abs(x); x = Math.sqrt(x); return x }
function intArg(n: i32): f64 { const r: f64 = Math.sqrt(n) + Math.abs(n) + Math.max(n, 2); return r }
console.log(own(-81), own(NaN), intArg(16), intArg(-9))
// A function replaced, an own property added, and both put back, while compiled code runs.
function len(x: f64, y: f64): f64 { return Math.sqrt(x * x + y * y) }
function sum(n: i32): f64 { let s: f64 = 0; for (let i: i32 = 0; i < n; i++) s += len(i, 4) + Math.abs(i - 100.5) + Math.floor(i / 3) + Math.hypot(i, 4) + Math.sin(i); return s }
console.log(sum(3000))
const sqrt = Math.sqrt, floor = Math.floor, hypot = Math.hypot
Math.sqrt = (x: number) => sqrt(x) + 1
Math.floor = (x: number) => floor(x) + 0.5
Math.hypot = () => ({ valueOf() { return 2 } }) as any
console.log(sum(3000), len(3, 4))
Math.sqrt = sqrt; Math.floor = floor; Math.hypot = hypot
console.log(sum(3000), len(3, 4))
;(Math as any).extra = 1
console.log(sum(3000), delete (Math as any).extra, sum(10))
// A result that raises: a `try` around it sees the error, and the variable keeps its value.
function thrown(): f64 { let v: f64 = 1; try { v = Math.abs({ valueOf() { throw new RangeError("no") } } as any) } catch (e) { return v + 0.5 } return v }
console.log(thrown())
// In a generator the call is the call as written.
function* gen(x: number) { const a = Math.abs(x); yield a; const b = Math.max(x, yield 0); yield b }
console.log([...gen(-3)].join())

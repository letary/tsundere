// A local fed by a lone guarded read holds `+x` on a miss (compile/infer.rs): `undefined` (a hole,
// an index past the end, a property a tuple lacks) becomes NaN. It is typed only where every use
// of it cannot tell: arithmetic, comparisons, tests, typed places. Any other use keeps it dynamic
// and its read exact. Each function here reads past the end of an array or a missing property, then
// uses the value one way; every line is what the untyped text prints.

type Vec3Like = V3 | readonly [number, number, number] | number[]

class V3 implements Struct {
  x: f64
  y: f64
  z: f64
  constructor(x: number, y: number, z: number) {
    this.x = x
    this.y = y
    this.z = z
  }
}

const cx = (v: Vec3Like): number => (v as { x?: number }).x ?? (v as ArrayLike<number>)[0]

// Typed: every use is arithmetic, a comparison or a test.
function arith(a: f64[], i: number) {
  const x = a[i]
  return [x * 2, x - 1, x + 1, -x, x / 4, x % 3, x ** 2, x | 0, ~x, x < 1, x >= 1, x === 1, x !== 2, x == 3, x ? "t" : "f", !x, x || 9].join(" ")
}

// Typed: tests and the left of `||` (a truthy value is the same number either way).
function tests(a: f64[], i: number) {
  const x = a[i]
  let n = 0
  if (x) n += 1
  while (x && n < 3) n++
  return n + " " + (x || -1)
}

// Typed: stored into places that convert whatever they are given (a typed array, a typed
// parameter, `Math`).
function stores(a: f64[], i: number, t: Float64Array) {
  const x = a[i]
  t[0] = x
  return [t[0], twice(x), Math.max(x, 0), Math.abs(x)].join(" ")
}

function twice(v: f64): f64 {
  return v * 2
}

// Dynamic: a struct's field and a dense array's element are predictions, and the object may be a
// plain one (a parameter declared `f64[]` given a `number[]`), which would take NaN for undefined.
function fields(a: f64[], i: number, v: V3, out: f64[]) {
  const x = a[i]
  v.x = x
  out[0] = x
  return [v.x, out[0]].join(" ")
}

// Dynamic: each of these could tell `undefined` from NaN (an element written at it is one too:
// a property named `NaN` is not one named `undefined`).
function probeUndefined(a: f64[], i: number) {
  const x = a[i]
  return x === undefined ? "hole" : x
}
function probeNullish(a: f64[], i: number) {
  const x = a[i]
  return x ?? "none"
}
function probeTypeof(a: f64[], i: number) {
  const x = a[i]
  return typeof x
}
function probeTemplate(a: f64[], i: number) {
  const x = a[i]
  return `${x}`
}
function probeConcat(a: f64[], i: number) {
  const x = a[i]
  return "v" + x
}
function probeArg(a: f64[], i: number) {
  const x = a[i]
  return String(x)
}
function probePush(a: f64[], i: number) {
  const x = a[i]
  const out: number[] = []
  out.push(x)
  return out[0]
}
function probeReturn(a: f64[], i: number) {
  const x = a[i]
  return x
}
function probeStore(a: f64[], i: number) {
  const x = a[i]
  const o = { v: x }
  return o.v
}
function probeAnd(a: f64[], i: number) {
  const x = a[i]
  return x && 1
}
function probeCopy(a: f64[], i: number) {
  const x = a[i]
  const y = x
  return y === undefined
}
function probeEqual(a: f64[], i: number, j: number) {
  const x = a[i]
  const y = a[j]
  return x === y
}
function probeKey(a: f64[], i: number) {
  const x = a[i]
  const o: Record<string, number> = {}
  o[x] = 1
  return Object.keys(o).join()
}

// A field helper on a tuple: the property is missing, the helper's `??` reads the element.
function helper(v: Vec3Like) {
  const x = cx(v)
  return x * 2
}
function helperProbe(v: Vec3Like) {
  const x = cx(v)
  return x === undefined ? "missing" : x
}

const a: f64[] = [1, 0, 2.5]
for (const i of [0, 1, 7]) print(i, arith(a, i))
for (const i of [0, 1, 7]) print(i, tests(a, i))
print(stores(a, 2, new Float64Array(1)), stores(a, 9, new Float64Array(1)))
print(fields(a, 2, new V3(0, 0, 0), [0]), fields(a, 9, { x: 0 } as any, [0]))
for (const i of [2, 9]) {
  print(probeUndefined(a, i), probeNullish(a, i), probeTypeof(a, i), probeTemplate(a, i), probeConcat(a, i), probeArg(a, i))
  print(probePush(a, i), probeReturn(a, i), probeStore(a, i), probeAnd(a, i), probeCopy(a, i), probeEqual(a, i, i + 10), probeKey(a, i))
}
print(helper(new V3(1, 2, 3)), helper([4, 5, 6]), helper([] as any), helperProbe([] as any), helperProbe([7, 8, 9]))

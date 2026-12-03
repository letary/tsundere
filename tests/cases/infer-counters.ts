// @jit: ranged
// Loop counters proved int32 without a wrapper (compile/counter.rs): a bound that is a `length`
// (an array's, a typed array's, a string's, a plain array's where `f64[]` was declared), an
// inferred `i32`, a literal; steps other than one; `<=`; counting down; index arithmetic proved in
// the int32 range (`i * 4 + 1`). And counters that must not be proved: a step that could pass 2^31
// - 1 under the bound it has, which run on past it here exactly as the untyped text does.


function sum(a: f64[]): number {
  let s = 0
  for (let i = 0; i < a.length; i++) s += a[i]
  return s
}

function rgba(px: Uint8ClampedArray): number {
  let r = 0, g = 0
  for (let p = 0; p < px.length; p += 4) {
    r += px[p]
    g += px[p + 1]
  }
  return r * 1000 + g
}

function down(a: f64[]): number {
  let s = 0
  for (let i = a.length - 1; i >= 0; i--) s = s * 2 + a[i]
  return s
}

function words(s: string): number {
  let n = 0
  for (let i = 0; i <= s.length - 1; i += 2) n += s.charCodeAt(i)
  return n
}

function ranged(): number {
  let t = 0
  for (let i = 0; i < 16; i++) {
    const k = i * 4 + 1
    t += k
  }
  return t
}

function whileLen(a: number[]): number {
  let i = 0, s = 0
  while (i < a.length) {
    s += a[i] * i
    i += 3
  }
  return s
}

// Not proved: `<=` against an int32 that may be 2^31 - 1, a step of 8 against one that may be
// 2^31 - 2. Started near the top, they pass 2^31 - 1 as numbers do.
function nearTop(n: i32, from: i32): string {
  const seen: number[] = []
  for (let i = from; i <= n; i += 4) seen.push(i)
  for (let j = from; j < n; j += 8) seen.push(j)
  return seen.join(" ")
}

function nearBottom(lo: i32): string {
  const seen: number[] = []
  for (let i = lo + 3; i >= lo; i -= 2) seen.push(i)
  return seen.join(" ")
}

// Integer arithmetic with no bound is no counter: a double, never wrapped.
function hash(s: string): number {
  let h = 0
  for (let i = 0; i < s.length; i++) h = h * 31 + (s.charCodeAt(i) | 0)
  return h
}

// A counter written in the body is no counter; one the bound grows under still is.
function written(n: i32): number {
  let c = 0
  for (let i = 0; i < n; i++) {
    if (i === 2) i += 5
    c++
  }
  return c
}

function growing(a: number[]): number {
  for (let i = 0; i < a.length && a.length < 20; i++) a.push(i)
  return a.length
}

const dense: f64[] = [1.5, 2, 3, 4.25]
const px = new Uint8ClampedArray(64)
for (let i = 0; i < px.length; i++) px[i] = (i * 37) & 255
print(sum(dense), sum([1, 2, 3] as any), sum(new Float64Array([0.5, 0.25]) as any))
print(rgba(px), down(dense), down([] as any), words("counters"), ranged(), whileLen([5, 6, 7, 8, 9, 10, 11]))
print(nearTop(2147483647, 2147483640), nearTop(2147483646, 2147483630))
print(nearBottom(-2147483648))
print(hash("a fairly long string to pass 2^31"), written(10), growing([1, 2]))

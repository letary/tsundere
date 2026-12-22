// builtin-array-sort-numbers.js for TypeScript's forms: comparators whose parameters are declared
// `f64` (a gate at the entry, then a subtraction of doubles), `i32` (a gate that truncates, given
// int32s only here, where it changes nothing) or `number` (a hint), and dense `f64[]` / `i32[]`
// arrays sorted in place, with and without a comparator. Each order is compared with a comparator
// that must be called, element by element; orders a NaN makes depend on the algorithm and are not
// printed.
const fmt = (a: ArrayLike<number>) => Array.from(a, (x) => (Object.is(x, -0) ? "-0" : String(x))).join(" ")
const same = (a: ArrayLike<number>, b: ArrayLike<number>) => a.length === b.length && Array.from(a).every((x, i) => Object.is(x, b[i]))
let calls = 0
const up = (a: number, b: number) => (calls++, a - b)
const down = (a: number, b: number) => (calls++, b - a)
const ups = [
  (a: f64, b: f64): f64 => a - b,
  (a: f64, b: f64) => a - b,
  (a: number, b: number) => a - b,
  (a: any, b: any) => a - b,
  function (a: f64, b: f64): f64 {
    return a - b
  },
]
const downs = [(a: f64, b: f64): f64 => b - a, (a: f64, b: f64) => b - a, (a: number, b: number): number => b - a]
// (An `i32` result would wrap the difference of two int32s far apart, where JS does not.)
const intUps = [(a: i32, b: i32) => a - b]
const intDowns = [(a: i32, b: i32) => b - a]

let seed = 99
const rnd = () => ((seed = (Math.imul(seed, 1103515245) + 12345) | 0) >>> 8) / (1 << 24)
const make = (n: i32, f: (i: number) => number) => Array.from({ length: n }, (_, i) => f(i))
const doubles = {
  zeros: [3, -0, 0, 1.5, -Infinity, Infinity, -0, 2, 0, -1, 0.25, -0.25],
  "with NaN": make(500, () => (rnd() < 0.1 ? NaN : [0, -0, rnd()][Math.floor(rnd() * 3)])),
  random: make(5000, () => rnd() * 100 - 50),
}
for (const [name, a] of Object.entries(doubles)) {
  const want = a.slice().sort(up)
  const wantDown = a.slice().sort(down)
  const ok = ups.every((f) => same(a.slice().sort(f), want) && same(a.toSorted(f), want))
  const okDown = downs.every((f) => same(a.slice().sort(f), wantDown) && same(a.toSorted(f), wantDown))
  print(name, ok, okDown, name === "zeros" ? fmt(want) + " | " + fmt(wantDown) : "")
}
const ints = {
  small: [5, -3, 0, 2147483647, -2147483648, 7, 0, -1],
  random: make(5000, () => Math.floor(rnd() * 4294967296) - 2147483648),
}
for (const [name, a] of Object.entries(ints)) {
  const want = a.slice().sort(up)
  const wantDown = a.slice().sort(down)
  const ok = ups.concat(intUps).every((f) => same(a.slice().sort(f), want))
  const okDown = downs.concat(intDowns).every((f) => same(a.slice().sort(f), wantDown))
  print(name, ok, okDown, name === "small" ? fmt(want) + " | " + fmt(wantDown) : "")
}

// Dense arrays: sorted in place, their numbers written back of their kind.
const d: f64[] = [3, -0, 0.5, 2, -7.25, 0, 1e21, 1e-7, 10, 9]
const d2: f64[] = d.slice()
d.sort((a: f64, b: f64): f64 => a - b)
d2.sort(up)
print("f64[]", same(d, d2), fmt(d))
const e: f64[] = [3, -0, 0.5, 2, -7.25, 0, 1e21, 1e-7, 10, 9]
e.sort()
print("f64[] default", fmt(e), d.toSorted().join(), fmt(d.toSorted((a, b) => b - a)))
const w: i32[] = [9, 8, -1, 100, 25, 3, -20, 0]
const w2: i32[] = w.slice()
w.sort((a, b) => b - a)
w2.sort(down)
print("i32[]", same(w, w2), fmt(w))
w.sort()
print("i32[] default", fmt(w), w.toSorted((a, b) => a - b).join())

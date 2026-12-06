// Untyped functions called from compiled (typed) code: a small one is compiled for its compiled
// callers at its second such call (`JIT_COMPILE_CALLEE`), and the interpreter's calls of it stay
// interpreted. Every result must be what the interpreter gives.

// Helpers a typed function calls: plain, with a closure's captured variable, with a branch.
const cx = (v) => v.x ?? v[0]
let bias = 10
const biased = (v) => v + bias
const pick = (v, w) => (v > w ? v : w)

function sum(n: i32, o): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) s = s + f64(cx(o)) + f64(biased(i)) + f64(pick(i, 3))
  return s
}
console.log(sum(1, { x: 1 }), sum(2, [5]), sum(6, { x: 2 }))
bias = 100
console.log(sum(4, { x: 1 }), cx({ x: 7 }), cx([8]), biased(1), pick(1, 2))

// Closures of one function made before and after it was compiled, each with its own variable.
function adder(k) {
  return (v) => v + k
}
const add1 = adder(1)
function apply(n: i32, f): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) s = s + f64(f(i))
  return s
}
console.log(apply(5, add1), apply(5, adder(2)), apply(5, add1), apply(1, adder(1000)))

// Getters, setters and methods of several classes at one site.
class A {
  _v = 1
  get v() { return this._v }
  set v(x) { this._v = x * 2 }
  twice(x) { return x * 2 }
}
class B {
  _v = 5
  get v() { return this._v + 0.5 }
  set v(x) { this._v = x }
  twice(x) { return x + x + 1 }
}
function walk(n: i32, o): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) {
    s = s + f64(o.v) + f64(o.twice(i))
    o.v = i
  }
  return s
}
const a = new A(), b = new B()
console.log(walk(4, a), walk(4, b), walk(3, a), walk(3, b), a.v, b.v, a.twice(4), b.twice(4))

// A callee that throws, from compiled code: caught by the caller's caller, and by a handler in
// the compiled function itself.
const strict = (v) => {
  if (v > 3) throw new RangeError("over " + v)
  return v
}
function guarded(n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) s = s + f64(strict(i))
  return s
}
function caught(n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) {
    try {
      s = s + f64(strict(i))
    } catch (e) {
      s = s - 1
    }
  }
  return s
}
console.log(guarded(3), guarded(4))
try {
  guarded(9)
} catch (e) {
  console.log(e.name, e.message)
}
console.log(caught(8))

// A recursive untyped function, and one called with fewer and more arguments than it declares.
const fact = (n) => (n < 2 ? 1 : n * fact(n - 1))
const two = (p, q) => (p === undefined ? -1 : p) + (q === undefined ? -10 : q)
function mixed(n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) s = s + f64(fact(i)) + f64(two(i)) + f64(two(i, 1)) + f64(two(i, 1, 2))
  return s
}
console.log(mixed(1), mixed(6), fact(10), two(), two(1, 2, 3))

// The callee replaced between calls: the site meets another function, then a native one.
let op = (v) => v + 1
function through(n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) s = s + f64(op(i))
  return s
}
console.log(through(5))
op = (v) => v * 3
console.log(through(5))
op = Math.abs
console.log(through(5))
op = function (v) { return arguments.length + v }
console.log(through(5))

// A function too large to be compiled for its callers, a generator and an async function.
const big = (v) => {
  let r = v
  r = r + 1; r = r * 2; r = r - 3; r = r + 4; r = r * 5; r = r - 6; r = r + 7; r = r * 2
  r = r + 1; r = r * 2; r = r - 3; r = r + 4; r = r * 5; r = r - 6; r = r + 7; r = r % 1000
  r = r + 1; r = r * 2; r = r - 3; r = r + 4; r = r * 5; r = r - 6; r = r + 7; r = r * 2
  r = r + 1; r = r * 2; r = r - 3; r = r + 4; r = r * 5; r = r - 6; r = r + 7; r = r % 1000
  return r
}
function* gen(v) { yield v }
async function later(v) { return v }
function others(n: i32): f64 {
  let s: f64 = 0
  for (let i: i32 = 0; i < n; i++) {
    s = s + f64(big(i))
    const g = gen(i), p = later(i)
    s = s + f64(g.next().value) + f64(p instanceof Promise ? 1 : 0)
  }
  return s
}
console.log(others(1), others(5))

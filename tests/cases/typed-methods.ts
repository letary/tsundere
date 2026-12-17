// @jit: scaled, inner, lerp, mix
// Functions called as values may declare f64 / i32 parameters and results (compile/objects.rs,
// `gated`): a method of a class with typed fields or an ordinary one, an object literal's method, an arrow,
// a function expression, a function declared in a function. A typed parameter is a gate at the
// entry (`+x` / `x | 0`); the result is held to its type. Called with numbers, they compute what
// the untyped text does; a typed method's result read on a predicted instance is a number
// (compile/convert.rs).

class V {
  x: f64 = 0
  y: f64 = 0
  constructor(x: number, y: number) {
    this.x = x
    this.y = y
  }
  lengthSq(): f64 {
    return this.x * this.x + this.y * this.y
  }
  scaled(k: f64): V {
    return new V(this.x * k, this.y * k)
  }
  dot(o: V): f64 {
    return this.x * o.x + this.y * o.y
  }
  index(i: i32, n: i32): i32 {
    return i32(i * n + 1)
  }
}

class Account {
  balance = 0
  deposit(amount: f64): number {
    this.balance += amount
    return this.balance
  }
  get double(): f64 {
    return f64(this.balance * 2)
  }
}

const o = {
  mix(a: f64, b: f64): f64 {
    return a * 0.25 + b * 0.75
  },
}

const lerp = (a: f64, b: f64, t: f64): f64 => a + (b - a) * t
const clampI = function (v: i32, lo: i32, hi: i32): i32 {
  return v < lo ? lo : v > hi ? hi : v
}

function outer(n: number): number {
  function inner(k: f64): f64 {
    return k * k + 1
  }
  let s = 0
  for (let i = 0; i < n; i++) s += inner(i)
  return s
}

function useResults(v: V, w: V): number {
  const d = v.dot(w)
  const l = v.lengthSq()
  return d / l
}

const v = new V(3, 4), w = new V(-1, 2)
const acct = new Account()
acct.deposit(10.5)
// `scaled` is called twice too: it has no loop (its `new`'s miss stub jumps back, which is none).
v.scaled(2)
print(v.lengthSq(), v.scaled(0.5).x, v.dot(w), v.index(7, 3), acct.deposit(2.25), acct.double)
// `mix` and `lerp` are called twice: compiled at the second call (a function with no loop waits for
// one: docs/jit.md).
o.mix(4, 8), lerp(1, 3, 0.25)
print(o.mix(4, 8), lerp(1, 3, 0.25), clampI(15, 0, 10), clampI(-3, 0, 10), clampI(5, 0, 10), outer(5))
print(useResults(v, w), useResults(w, v), useResults({ x: 1, y: 1, dot: () => 3, lengthSq: () => 4 } as any, w))

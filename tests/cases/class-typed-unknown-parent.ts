// @jit: twice, bump
// Typed fields of a class whose parent the compiler cannot see (docs/language.md, "Typed
// fields"): a class made by a function from the class it is given, and a class whose heritage is
// a call. Where its fields are depends on the parent's fields, which differ from one parent to
// another: each guard proves the slot at run time, so one method's code reads its field at
// another slot for each class the function made. Every result is the untyped text's.
type Ctor = new (...a: any[]) => object

function Tagged(Base: Ctor) {
  return class extends Base {
    t: f64 = 2
    k: i32 = 1
    twice(): number { return this.t * 2 + this.k }
    bump(by: f64): void {
      this.t = this.t + by
      this.k = this.k + 1
    }
  }
}
class None {}
class Two { a: f64 = 1; b = "b" }
class Five { a = 1; b = 2; c = 3; d: f64 = 4; e = 5 }
const T0 = Tagged(None)
const T2 = Tagged(Two)
const T5 = Tagged(Five)
const xs = [new T0(), new T2(), new T5(), new T5(), new T2()]
let sum = 0
for (let i = 0; i < 200; i++) {
  for (const x of xs) {
    x.bump(0.5)
    sum += x.twice()
  }
}
print(sum, xs.map((x) => x.twice()).join(), xs.map((x) => Object.keys(x).join("")).join(" "))

// A heritage that is a call: the parent is known only when the class is made.
const pick = (n: number): Ctor => (n > 0 ? Five : Two)
class Leaf extends pick(1) {
  q: f64 = 0.25
  r: i32 = 7
  get(): number { return this.q * this.r }
}
let g = 0
for (let i = 0; i < 300; i++) g += new Leaf().get()
const l = new Leaf()
print(g, l.get(), JSON.stringify(l))

// A getter or a method declared to return `f64` / `i32` gives a number where it is read or
// called: arithmetic on it is typed with no `f64(...)` around it, and a variable it starts is
// typed too (docs/language.md, "Inference"). A getter or a method declared `number` stays as
// written.
class Wheel {
  fv: f64 = 0.5
  n: number = 3
  k: i32 = 4
  state(i: i32): f64 { return this.fv * i }
  get slip(): f64 { return this.state(1) }
  get count(): i32 { return i32(this.k) }
  get raw(): number { return this.n }
  len(): f64 { return this.fv + 1 }
  steps(): i32 { return i32(this.k * 2) }
  cnt(): number { return this.n }
}

function use(w: Wheel): number {
  const a = w.slip * 2
  const b = w.len() * a
  const c = w.raw * 2
  const d = w.cnt() * 2
  const e = w.count + w.steps()
  return a + b + c + d + e
}

function compare(w: Wheel, lim: number): string {
  return (w.slip < lim ? "under" : "over") + " " + (w.len() >= lim ? "long" : "short")
}

const ws = [new Wheel(), new Wheel()]
ws[1]!.fv = 2.25
ws[1]!.k = 7
let t = 0
for (let i = 0; i < 6; i++) for (const w of ws) t += use(w)
console.log(t, use(ws[0]!), use(ws[1]!))
console.log(compare(ws[0]!, 1), compare(ws[1]!, 1), compare(ws[1]!, 4))

// What is not the class: its getter and method give what they give, converted as declared.
const fake = { slip: 3, count: 2, raw: 1, len: () => 5, steps: () => 1, cnt: () => 2 } as unknown as Wheel
console.log(use(fake), compare(fake, 4))
const sub = new (class extends Wheel { get slip(): f64 { return 10 } })()
console.log(use(sub), compare(sub, 4))

// @jit: spread, scaled
// A call of a `Math` function in a region (a typed field's guarded write, `p.x += Math.sqrt(...)`;
// a typed tree of guarded reads): `MathNF`, whose miss restarts the region as written. A `Math`
// function replaced, `Math` given a property, a receiver that is no instance of the class, an argument
// that is no number: each runs what the text says, the replaced function called once per call
// as written, in JS's order.
class Totals {
  spread: f64 = 0
  n: i32 = 0
}
class P {
  x: f64 = 0
  y: f64 = 0
  constructor(x: f64, y: f64) { this.x = x; this.y = y }
}

function spread(t: Totals, a: P, b: P): void {
  const dx = a.x - b.x, dy = a.y - b.y
  t.spread += Math.sqrt(dx * dx + dy * dy) * 0.001
  t.n += Math.max(dx, dy) > 0 ? 1 : 0
}
function scaled(t: Totals, p: P): f64 {
  t.spread = Math.hypot(p.x, p.y) + Math.abs(p.x - p.y) * Math.min(p.x, 2)
  return Math.floor(p.x * 10) / 10 + Math.pow(p.y, 2)
}

const t = new Totals()
const ps: P[] = []
for (let i = 0; i < 20; i++) ps.push(new P(i * 0.75, 20 - i * 1.5))
let r = 0
for (let k = 0; k < 200; k++) {
  for (let i = 1; i < ps.length; i++) spread(t, ps[i], ps[i - 1])
  r += scaled(t, ps[k % ps.length])
}
print("typed", t.spread, t.n, r)

// A receiver that left its layout, and one that is an ordinary object.
const loose: any = new Totals()
loose.extra = 1
spread(loose, ps[1], ps[0])
const plain: any = { spread: "s", n: 0 }
spread(plain, ps[1], ps[0])
print("receivers", loose.spread, plain.spread, scaled(plain, ps[3]), plain.spread)

// `Math.sqrt` replaced: called once per call, after the field's read, as written.
const log: string[] = []
const sqrt = Math.sqrt
const counted = new Totals()
const getter = {
  get spread() { log.push("get"); return 1 },
  set spread(v: number) { log.push("set " + v) },
  n: 0,
}
Math.sqrt = (x: number) => { log.push("sqrt " + x); return sqrt(x) }
spread(counted, ps[2], ps[0])
spread(getter as any, ps[2], ps[0])
print("replaced", counted.spread, log.join())
Math.sqrt = sqrt
log.length = 0
// A function of two arguments replaced, then `Math` given a property (its shape changes).
const hypot = Math.hypot
Math.hypot = (a: number, b: number) => { log.push("hypot"); return a + b }
print("hypot", scaled(counted, ps[4]), counted.spread, log.join())
Math.hypot = hypot
;(Math as any).extra = 1
print("shape", scaled(counted, ps[5]), counted.spread)
// Arguments that are no numbers, through `any`.
const odd: any = new P(1, 2)
odd.x = "3"
print("odd", scaled(t, odd), t.spread)

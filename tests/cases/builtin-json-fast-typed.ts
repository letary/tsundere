// `JSON.stringify` of what declared types make: instances in a class's typed layout (fields `f64` /
// `i32` in slots of their kind), object literals in a literal layout, dense arrays (`f64[]`,
// `i32[]`), and each of them after it has left its layout or kind. The plain call against the
// generic path (an identity replacer), and the text itself, which node prints the same.
class Particle {
  x: f64 = 0
  y: f64 = 0
  hits: i32 = 0
  name: string = "p"
  tags: string[] = []
  constructor(x: f64, y: f64) {
    this.x = x
    this.y = y
  }
}
type Vec2 = { x: f64; y: f64 }
type Body = { at: Vec2; mass: f64; id: i32; label: string }

const show = (label: string, v: any) => {
  const a = JSON.stringify(v)
  const b = JSON.stringify(v, (k, x) => x)
  print(label, a, a === b ? "same" : "DIFFERENT: " + b)
}

const ps: Particle[] = []
for (let i = 0; i < 4; i++) {
  const p = new Particle(i * 0.5, -i)
  p.hits = i * 3
  ps.push(p)
}
ps[1].x = -0
ps[2].y = 1 / 0
ps[3].x = 0 / 0
show("particles:", ps)
const odd: any = new Particle(1, 2)
odd.extra = [1]
show("a property added:", odd)
const gone: any = new Particle(3, 4)
delete gone.hits
show("a field deleted:", gone)
const frozen = Object.freeze(new Particle(5, 6))
show("frozen:", frozen)
const indexed: any = new Particle(7, 8)
indexed[1] = "one"
indexed[0] = "zero"
show("integer keys added:", indexed)

const body: Body = { at: { x: 1.5, y: -2 }, mass: 10, id: 7, label: "b" }
show("a literal layout:", body)
const bodies: Body[] = [body, { at: { x: 0, y: 0 }, mass: 1 / 3, id: -1, label: "\"q\"" }]
show("literals in an array:", bodies)

const d: f64[] = [0, -0, 1.5, 1e21, 1e-7, 0 / 0, 1 / 0, -1 / 0, 123456789.125]
show("f64[]:", d)
const w: i32[] = [0, -1, 2147483647, -2147483648, 42]
show("i32[]:", w)
const empty: f64[] = []
show("empty f64[]:", { empty, nested: [d.slice(0, 2), w.slice(0, 2)] })
const closed: f64[] = [1, 2, 3]
Object.freeze(closed)
show("a frozen f64[]:", closed)
const named: f64[] = [1.5, 2.5]
;(named as any).extra = "not written"
show("an f64[] with a named property:", named)
print(JSON.stringify({ d, w, ps: ps.slice(0, 2) }, null, 2))

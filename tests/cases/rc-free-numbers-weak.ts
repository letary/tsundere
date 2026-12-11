// @engine: the engine counts references, so a WeakRef's target is gone the moment its last strong reference is, where a collector keeps it until it runs
// @jit: drops
// A weak reference to an object whose free is giving its cell back (a typed layout of numbers:
// docs/values.md, "Reference counting"): the free empties it, and a new object at the cell's
// address is not what it answers for. Every tenth instance is kept; the answers are read once
// the frame that made them is gone (its dead temporaries with it).
class Vec3 {
  x: f64 = 0
  y: f64 = 0
  z: f64 = 0
  constructor(x: number, y: number, z: number) {
    this.x = x
    this.y = y
    this.z = z
  }
}

const refs: WeakRef<Vec3>[] = []
const keep: Vec3[] = []

function drops(from: i32, n: i32): f64 {
  let s: f64 = 0
  const end: i32 = i32(from + n)
  for (let i: i32 = from; i < end; i++) {
    const v: Vec3 = new Vec3(i, 0, 0)
    refs.push(new WeakRef(v))
    if (i % 10 === 0) keep.push(v)
    s += v.x
  }
  return s
}

function alive(): string {
  let n = 0
  let sum = 0
  for (const r of refs) {
    const t = r.deref()
    if (t !== undefined) {
      n++
      sum += t.x
    }
  }
  return n + ":" + sum
}

print(drops(0, 100), alive())
print(drops(100, 100), alive())
keep.length = 5
print(alive())

// Converting reads that miss (compile/convert.rs): a local typed by inference whose guarded read
// meets what it did not predict converts it as `+x` and goes on typed. Every case here is legal
// TypeScript and prints what the untyped text does: a tuple where an instance with typed fields is predicted (the
// helper's `??` reads the element), a plain object of the instance's shape, an ordinary array and a
// typed array where `f64[]` is declared, a hole, an index past the end, a getter (run once, in
// order), a `length` of each kind of array.

type Vec3Like = Vec3 | readonly [number, number, number] | number[]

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

const cx = (v: Vec3Like): number => (v as { x?: number }).x ?? (v as ArrayLike<number>)[0]
const cy = (v: Vec3Like): number => (v as { y?: number }).y ?? (v as ArrayLike<number>)[1]
const cz = (v: Vec3Like): number => (v as { z?: number }).z ?? (v as ArrayLike<number>)[2]

function norm(v: Vec3Like): number {
  const x = cx(v), y = cy(v), z = cz(v)
  const l = Math.sqrt(x * x + y * y + z * z)
  return l === 0 ? 0 : (x + y + z) / l
}

function diff(a: Vec3, b: Vec3): number {
  const dx = a.x - b.x, dy = a.y - b.y, dz = a.z - b.z
  return dx * 100 + dy * 10 + dz
}

function tail(a: f64[], k: number): number {
  const n = a.length
  const last = a[n - 1]
  const past = a[n + k]
  return last * 2 + past
}

function avg(a: f64[]): number {
  let s = 0
  const n = a.length
  for (let i = 0; i < n; i++) s += a[i]
  return s / n
}

let reads = 0
const counted = {
  get x() {
    reads++
    return 10 * reads
  },
  y: 2,
  z: 3,
}

const sparse: number[] = [1, 2, 3]
delete sparse[1]
print(norm(new Vec3(1, 2, 2)), norm([1, 2, 2]), norm([3, 4] as any), norm({ x: 1, y: 1, z: 1 } as any))
print(diff(new Vec3(1, 2, 3), new Vec3(0.5, 1, 1)), diff({ x: 5, y: 5, z: 5 } as any, new Vec3(1, 1, 1)), diff({ x: 5 } as any, new Vec3(1, 1, 1)))
print(diff(counted as any, counted as any), reads)
const d: f64[] = [1, 2, 4]
print(tail(d, -2), tail([1, 2, 8] as any, -3), tail(new Float64Array([1, 2, 16]) as any, -1), tail(sparse as any, -2), tail(d, 0))
print(avg(d), avg([2, 4] as any), avg(new Float32Array([0.5, 1.5]) as any), avg(sparse as any))
